//! Speech of a remote, through Core Bluetooth.
//!
//! Core Bluetooth reports on a queue of its own, one thing after the other.
//! Whatever concerns its objects happens there as well, see [`Adapter::on`].

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc as queue;
use std::time::{Duration, Instant};

use dispatch2::{DispatchQueue, DispatchRetained};
use log::info;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_core_bluetooth::*;
use objc2_foundation::*;
use tokio::sync::mpsc;

use super::super::session::{Broken, Channel, LOOK, Packet, Told, converse};
use super::super::{NO_VOICE, Signal, atvv};
use super::access;

const NOT_ALLOWED: &str = "需要授权";
const BATTERY: &str = "180F";
const BATTERY_LEVEL: &str = "2A19";
/// The channels of a remote that is awake are open in a quarter of a second.
const OPENING: Duration = Duration::from_secs(10);
const QUESTION: Duration = Duration::from_secs(120);

/// What Core Bluetooth has to tell besides the messages of the remote.
enum News {
    /// Bluetooth was switched on or off.
    Power,
    Connected,
    /// The remote may be talked to.
    Open,
    /// It has no voice service.
    Mute,
    Gone,
    Failed(String),
}

/// Why there is no speech right now.
enum Trouble {
    /// Bluetooth is off, or this Mac has none.
    Off,
    /// This Mac does not know the remote.
    Unknown,
    /// This remote cannot talk.
    Mute,
    Other(String),
}

impl From<Broken<Trouble>> for Trouble {
    fn from(broken: Broken<Self>) -> Self {
        match broken {
            Broken::Remote(text) => Self::Other(text.into()),
            Broken::Channel(trouble) => trouble,
        }
    }
}

fn id(text: &str) -> Retained<CBUUID> {
    // SAFETY: a well-formed identifier.
    unsafe { CBUUID::UUIDWithString(&NSString::from_str(text)) }
}

/// The channels of the remote as they are found.
#[derive(Default)]
struct Channels {
    write: Option<Retained<CBCharacteristic>>,
    charge: Option<Retained<CBCharacteristic>>,
    /// How many of the two that the remote sends on are followed.
    followed: u8,
}

struct Ears {
    news: queue::Sender<News>,
    packets: queue::Sender<Packet>,
    signals: Option<mpsc::Sender<Signal>>,
    channels: RefCell<Channels>,
}

define_class!(
    // SAFETY: NSObject asks nothing of those that extend it, and this does not
    // implement Drop. The queue calls one method at a time.
    #[unsafe(super(NSObject))]
    #[name = "InkstandRemote"]
    #[ivars = Ears]
    struct Listener;

    unsafe impl NSObjectProtocol for Listener {}

    unsafe impl CBCentralManagerDelegate for Listener {
        #[unsafe(method(centralManagerDidUpdateState:))]
        fn power(&self, _: &CBCentralManager) {
            self.tell(News::Power);
        }

        #[unsafe(method(centralManager:didConnectPeripheral:))]
        fn connected(&self, _: &CBCentralManager, remote: &CBPeripheral) {
            self.ivars().channels.take();
            self.tell(News::Connected);
            let wanted = NSArray::from_retained_slice(&[id(atvv::SERVICE), id(BATTERY)]);
            // SAFETY: called on the queue of Core Bluetooth, as all below.
            unsafe { remote.discoverServices(Some(&wanted)) };
        }

        #[unsafe(method(centralManager:didFailToConnectPeripheral:error:))]
        fn refused(&self, _: &CBCentralManager, _: &CBPeripheral, error: Option<&NSError>) {
            self.fail(error);
        }

        #[unsafe(method(centralManager:didDisconnectPeripheral:error:))]
        fn gone(&self, _: &CBCentralManager, _: &CBPeripheral, _: Option<&NSError>) {
            self.ivars().channels.take();
            self.tell(News::Gone);
        }
    }

    unsafe impl CBPeripheralDelegate for Listener {
        #[unsafe(method(peripheral:didDiscoverServices:))]
        fn services(&self, remote: &CBPeripheral, error: Option<&NSError>) {
            if error.is_some() {
                return self.fail(error);
            }
            // SAFETY: as above.
            let found = unsafe { remote.services() }.map(|list| list.to_vec()).unwrap_or_default();
            let voice = id(atvv::SERVICE);
            // SAFETY: as above.
            if !found.iter().any(|service| unsafe { service.UUID() } == voice) {
                return self.tell(News::Mute);
            }
            for service in found {
                // SAFETY: as above.
                unsafe { remote.discoverCharacteristics_forService(None, &service) };
            }
        }

        #[unsafe(method(peripheral:didDiscoverCharacteristicsForService:error:))]
        fn channels(&self, remote: &CBPeripheral, service: &CBService, error: Option<&NSError>) {
            if error.is_some() {
                return self.fail(error);
            }
            // SAFETY: as above.
            let found = unsafe { service.characteristics() }.map(|list| list.to_vec()).unwrap_or_default();
            for channel in found {
                // SAFETY: as above.
                let name = unsafe { channel.UUID() };
                if name == id(atvv::WRITE) {
                    self.ivars().channels.borrow_mut().write = Some(channel);
                } else if name == id(BATTERY_LEVEL) {
                    self.ivars().channels.borrow_mut().charge = Some(channel);
                } else if name == id(atvv::AUDIO) || name == id(atvv::CONTROL) {
                    // SAFETY: as above.
                    unsafe { remote.setNotifyValue_forCharacteristic(true, &channel) };
                }
            }
        }

        #[unsafe(method(peripheral:didUpdateNotificationStateForCharacteristic:error:))]
        fn following(&self, _: &CBPeripheral, _: &CBCharacteristic, error: Option<&NSError>) {
            if error.is_some() {
                return self.fail(error);
            }
            let mut channels = self.ivars().channels.borrow_mut();
            channels.followed += 1;
            if channels.followed == 2 && channels.write.is_some() {
                self.tell(News::Open);
            }
        }

        #[unsafe(method(peripheral:didUpdateValueForCharacteristic:error:))]
        fn heard(&self, _: &CBPeripheral, channel: &CBCharacteristic, error: Option<&NSError>) {
            // SAFETY: as above.
            let (name, value) = unsafe { (channel.UUID(), channel.value()) };
            let (None, Some(value)) = (error, value) else { return };
            let (ears, data) = (self.ivars(), value.to_vec());
            if name == id(atvv::AUDIO) {
                let _ = ears.packets.send(Packet::Audio(data));
            } else if name == id(atvv::CONTROL) {
                let _ = ears.packets.send(Packet::Control(data));
            } else if name == id(BATTERY_LEVEL)
                && let (Some(signals), Some(percent)) = (&ears.signals, data.first().filter(|percent| **percent <= 100))
            {
                let _ = signals.blocking_send(Signal::Battery(Some(*percent)));
            }
        }
    }
);

impl Listener {
    fn new(ears: Ears) -> Retained<Self> {
        let this = Self::alloc().set_ivars(ears);
        // SAFETY: the usual beginning of an object.
        unsafe { msg_send![super(this), init] }
    }

    fn tell(&self, news: News) {
        let _ = self.ivars().news.send(news);
    }

    fn fail(&self, error: Option<&NSError>) {
        let text = error.map_or_else(|| "no reason was given".into(), |e| e.localizedDescription().to_string());
        self.tell(News::Failed(text));
    }
}

/// The Bluetooth of this Mac as one remote needs it.
struct Adapter {
    manager: Retained<CBCentralManager>,
    listener: Retained<Listener>,
    queue: DispatchRetained<DispatchQueue>,
    remote: RefCell<Option<Retained<CBPeripheral>>>,
    news: queue::Receiver<News>,
    packets: queue::Receiver<Packet>,
}

impl Adapter {
    fn new(signals: Option<mpsc::Sender<Signal>>) -> Self {
        let ((news, told), (packets, heard)) = (queue::channel(), queue::channel());
        let listener = Listener::new(Ears { news, packets, signals, channels: RefCell::default() });
        let queue = DispatchQueue::new("io.github.kxhhsn.inkstand.remote", None);
        let quiet: Retained<AnyObject> = Retained::into_super(Retained::into_super(NSNumber::new_bool(false))).into();
        // SAFETY: the name belongs to the system, the listener lives as long
        // as the manager, and both use this queue.
        let manager = unsafe {
            let options = NSDictionary::from_retained_objects(&[CBCentralManagerOptionShowPowerAlertKey], &[quiet]);
            CBCentralManager::initWithDelegate_queue_options(
                CBCentralManager::alloc(),
                Some(ProtocolObject::from_ref(&*listener)),
                Some(&queue),
                Some(&options),
            )
        };
        Self { manager, listener, queue, remote: RefCell::default(), news: told, packets: heard }
    }

    /// Do something where Core Bluetooth does its own work, so that nothing
    /// changes meanwhile.
    fn on<R>(&self, work: impl FnOnce() -> R) -> R {
        struct Carried<T>(T);
        // SAFETY: this thread waits until the queue is done with it.
        unsafe impl<T> Send for Carried<T> {}
        let mut result = None;
        let job = Carried((work, &mut result));
        self.queue.exec_sync(move || {
            // All of it, and not only the parts.
            let job = job;
            let (work, result) = job.0;
            *result = Some(work());
        });
        result.expect("the queue has done it")
    }

    fn state(&self) -> CBManagerState {
        // SAFETY: on the queue, as everything below.
        self.on(|| unsafe { self.manager.state() })
    }

    /// Wait until macOS has told whether Bluetooth is on.
    fn ready(&self) -> Result<(), Trouble> {
        let begun = Instant::now();
        while matches!(self.state(), CBManagerState::Unknown | CBManagerState::Resetting)
            && begun.elapsed() < Duration::from_secs(3)
        {
            let _ = self.news.recv_timeout(Duration::from_millis(100));
        }
        if self.state() == CBManagerState::PoweredOn { Ok(()) } else { Err(Trouble::Off) }
    }

    /// Remotes with a voice service that are connected to this Mac.
    fn awake(&self) -> Vec<Retained<CBPeripheral>> {
        let voice = NSArray::from_retained_slice(&[id(atvv::SERVICE)]);
        // SAFETY: only called on the queue.
        unsafe { self.manager.retrieveConnectedPeripheralsWithServices(&voice) }.to_vec()
    }

    /// Choose the remote with this identity. Tells whether it is awake.
    fn choose(&self, identity: &str) -> Result<bool, Trouble> {
        self.on(|| {
            // SAFETY: on the queue.
            let same =
                |remote: &Retained<CBPeripheral>| unsafe { remote.identifier() }.UUIDString().to_string() == identity;
            let awake = self.awake().into_iter().find(same);
            let is_awake = awake.is_some();
            let known = awake.or_else(|| {
                let wanted = NSUUID::from_string(&NSString::from_str(identity))?;
                // SAFETY: on the queue.
                unsafe { self.manager.retrievePeripheralsWithIdentifiers(&NSArray::from_retained_slice(&[wanted])) }
                    .firstObject()
            });
            let remote = known.ok_or(Trouble::Unknown)?;
            // SAFETY: on the queue, and the listener outlives it, see `drop`.
            unsafe { remote.setDelegate(Some(ProtocolObject::from_ref(&*self.listener))) };
            *self.remote.borrow_mut() = Some(remote);
            Ok(is_awake)
        })
    }

    /// Ask for the remote. macOS connects it as soon as it is awake.
    fn connect(&self) {
        self.on(|| {
            if let Some(remote) = &*self.remote.borrow() {
                // SAFETY: on the queue.
                unsafe { self.manager.connectPeripheral_options(remote, None) };
            }
        });
    }

    fn disconnect(&self) {
        self.on(|| {
            if let Some(remote) = self.remote.take() {
                // SAFETY: on the queue.
                unsafe {
                    remote.setDelegate(None);
                    self.manager.cancelPeripheralConnection(&remote);
                }
            }
        });
    }

    /// Exchange voice messages with the remote until it goes to sleep.
    fn talk(&self, identity: &str, told: &mut Told, over: &dyn Fn() -> bool) -> Result<(), Trouble> {
        self.ready()?;
        let awake = self.choose(identity)?;
        // Without a voice it is looked at again now and then, silently.
        if told.state != NO_VOICE {
            told.state(if awake { "正在连接" } else { "等待唤醒" });
        }
        self.news.try_iter().for_each(drop);
        self.connect();
        let mut connected: Option<Instant> = None;
        loop {
            if over() || !access::may_talk() {
                return Ok(());
            }
            match self.news.recv_timeout(LOOK) {
                Ok(News::Open) => break,
                Ok(News::Connected) => {
                    connected = Some(Instant::now());
                    if told.state != NO_VOICE {
                        told.state("正在连接");
                    }
                }
                Ok(News::Mute) => return Err(Trouble::Mute),
                Ok(News::Gone) => return Ok(()),
                Ok(News::Failed(text)) => return Err(Trouble::Other(text)),
                Ok(News::Power) => self.ready()?,
                Err(_) if connected.is_some_and(|at| at.elapsed() > OPENING) => {
                    return Err(Trouble::Other("the remote does not open its channels".into()));
                }
                Err(_) => {}
            }
        }
        self.packets.try_iter().for_each(drop);
        Ok(converse(self, &self.packets, told, over)?)
    }
}

impl Drop for Adapter {
    fn drop(&mut self) {
        self.disconnect();
        // SAFETY: on the queue. Nothing is reported after this.
        self.on(|| unsafe { self.manager.setDelegate(None) });
    }
}

impl Channel for Adapter {
    type Error = Trouble;

    fn send(&self, data: &[u8]) -> Result<(), Trouble> {
        // What is sent before macOS is ready gets lost without a word.
        for _ in 0..100 {
            let sent = self.on(|| {
                let channels = self.listener.ivars().channels.borrow();
                let (Some(write), Some(remote)) = (&channels.write, &*self.remote.borrow()) else { return None };
                // SAFETY: on the queue.
                let ready = unsafe { remote.canSendWriteWithoutResponse() };
                if ready {
                    let how = CBCharacteristicWriteType::WithoutResponse;
                    // SAFETY: as above.
                    unsafe { remote.writeValue_forCharacteristic_type(&NSData::with_bytes(data), write, how) };
                }
                Some(ready)
            });
            match sent {
                Some(true) => return Ok(()),
                Some(false) => std::thread::sleep(Duration::from_millis(5)),
                None => break,
            }
        }
        Err(Trouble::Other("the remote cannot be written to".into()))
    }

    fn is_connected(&self) -> bool {
        // SAFETY: on the queue.
        let state = self.on(|| self.remote.borrow().as_ref().map(|remote| unsafe { remote.state() }));
        state == Some(CBPeripheralState::Connected)
    }

    fn ask_charge(&self) {
        self.on(|| {
            if let (Some(charge), Some(remote)) =
                (&self.listener.ivars().channels.borrow().charge, &*self.remote.borrow())
            {
                // SAFETY: on the queue.
                unsafe { remote.readValueForCharacteristic(charge) };
            }
        });
    }
}

/// Identity and name of the remotes that can talk and are connected.
pub fn talkers() -> Vec<(String, String)> {
    let adapter = Adapter::new(None);
    if adapter.ready().is_err() {
        return Vec::new();
    }
    // SAFETY: on the queue.
    let about = |remote: Retained<CBPeripheral>| unsafe {
        let name = remote.name().map(|name| name.to_string()).unwrap_or_default();
        (remote.identifier().UUIDString().to_string(), name)
    };
    adapter.on(|| adapter.awake().into_iter().map(about).collect())
}

/// Let macOS ask the user, and wait for the answer.
pub fn ask_permission() {
    let _asking = Adapter::new(None);
    let begun = Instant::now();
    while !access::was_asked_to_talk() && begun.elapsed() < QUESTION {
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Take what the remote hears until somebody sets `stop`.
pub fn serve(identity: &str, signals: &mpsc::Sender<Signal>, stop: &AtomicBool) {
    let identity = identity.to_ascii_uppercase();
    let mut told = Told::new(signals);
    let mut logged = String::new();
    let over = || stop.load(Ordering::Relaxed) || signals.is_closed();
    let rest = |seconds: u64| {
        let end = Instant::now() + Duration::from_secs(seconds);
        while !over() && Instant::now() < end {
            std::thread::sleep(LOOK);
        }
    };
    while !over() {
        if !access::may_talk() {
            told.state(NOT_ALLOWED);
            rest(1);
            continue;
        }
        let adapter = Adapter::new(Some(signals.clone()));
        while !over() && access::may_talk() {
            let end = adapter.talk(&identity, &mut told, &over);
            adapter.disconnect();
            match end {
                Ok(()) => logged.clear(),
                Err(Trouble::Off) => {
                    told.state("蓝牙不可用");
                    rest(2);
                }
                Err(Trouble::Unknown) => {
                    told.state("等待唤醒");
                    rest(2);
                }
                Err(Trouble::Mute) => {
                    told.state(NO_VOICE);
                    rest(30);
                }
                Err(Trouble::Other(text)) => {
                    if text != logged {
                        info!("遥控器语音连接中断：{text}");
                        logged = text;
                    }
                    told.state("正在重连");
                    rest(2);
                }
            }
        }
    }
}
