//! Speech of a remote, through the system's Bluetooth interface.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc as queue;
use std::time::{Duration, Instant};

use log::{debug, info};
use tokio::sync::mpsc;
use windows::Devices::Bluetooth::GenericAttributeProfile::{
    GattCharacteristic, GattClientCharacteristicConfigurationDescriptorValue, GattCommunicationStatus,
    GattDeviceService, GattOpenStatus, GattSession, GattSharingMode, GattValueChangedEventArgs, GattWriteOption,
};
use windows::Devices::Bluetooth::{BluetoothCacheMode, BluetoothConnectionStatus, BluetoothLEDevice};
use windows::Foundation::TypedEventHandler;
use windows::Storage::Streams::{DataReader, DataWriter, IBuffer};
use windows::core::{Error, GUID, HRESULT, IInspectable};

use super::super::atvv;
use super::super::session::{Broken, Channel, LOOK, Packet, Told, converse};
use super::super::{NO_VOICE, Signal};

const BATTERY: &str = "0000180f-0000-1000-8000-00805f9b34fb";
const BATTERY_LEVEL: &str = "00002a19-0000-1000-8000-00805f9b34fb";
/// After so long without the remote, everything is opened anew.
const ANEW: Duration = Duration::from_secs(60);

/// Why there is no speech right now.
enum Trouble {
    Asleep,
    /// Another program has the channel, for example one for dictation.
    Busy,
    /// This remote cannot talk.
    Mute,
    Other(Error),
}

impl From<Error> for Trouble {
    fn from(e: Error) -> Self {
        Self::Other(e)
    }
}

impl From<Broken<Trouble>> for Trouble {
    fn from(broken: Broken<Self>) -> Self {
        match broken {
            Broken::Remote(text) => failure(text),
            Broken::Channel(trouble) => trouble,
        }
    }
}

type Outcome<T> = Result<T, Trouble>;

fn guid(text: &str) -> GUID {
    GUID::from_u128(u128::from_str_radix(&text.replace('-', ""), 16).expect("valid identifier"))
}

fn failure(text: &str) -> Trouble {
    Trouble::Other(Error::new(HRESULT(0x8000_4005_u32 as i32), text))
}

fn check(status: GattCommunicationStatus) -> Outcome<()> {
    match status {
        GattCommunicationStatus::Success => Ok(()),
        GattCommunicationStatus::Unreachable => Err(Trouble::Asleep),
        GattCommunicationStatus::AccessDenied => Err(Trouble::Busy),
        other => Err(failure(&format!("the remote answered with status {}", other.0))),
    }
}

/// Whether a paired device has the voice service this program understands.
pub fn is_offered(device: &BluetoothLEDevice) -> bool {
    let ask = || device.GetGattServicesForUuidWithCacheModeAsync(guid(atvv::SERVICE), BluetoothCacheMode::Cached);
    let count = ask().and_then(|asked| asked.join()?.Services()?.Size());
    count.is_ok_and(|count| count > 0)
}

/// The remote. Windows connects it again by itself for as long as this lives.
struct Link {
    device: BluetoothLEDevice,
    session: Option<GattSession>,
    token: i64,
    changes: queue::Receiver<()>,
}

impl Link {
    fn open(address: u64) -> Result<Self, Error> {
        let device = BluetoothLEDevice::FromBluetoothAddressAsync(address)?.join()?;
        let (sender, changes) = queue::channel();
        let token = device.ConnectionStatusChanged(&TypedEventHandler::<BluetoothLEDevice, IInspectable>::new(
            move |_, _| {
                let _ = sender.send(());
                Ok(())
            },
        ))?;
        let session = device.BluetoothDeviceId().and_then(|id| GattSession::FromDeviceIdAsync(&id)?.join()).ok();
        if let Some(session) = session.as_ref().filter(|s| s.CanMaintainConnection().unwrap_or(false)) {
            let _ = session.SetMaintainConnection(true);
        }
        Ok(Self { device, session, token, changes })
    }

    fn is_connected(&self) -> bool {
        self.device.ConnectionStatus().is_ok_and(|status| status == BluetoothConnectionStatus::Connected)
    }

    fn is_paired(&self) -> bool {
        self.device.DeviceInformation().and_then(|about| about.Pairing()?.IsPaired()).unwrap_or(true)
    }

    /// Wait until the connection changes, but not long.
    fn wait(&self) {
        let _ = self.changes.recv_timeout(LOOK);
    }
}

impl Drop for Link {
    /// Windows runs out of memory for Bluetooth if these are only forgotten.
    fn drop(&mut self) {
        let _ = self.device.RemoveConnectionStatusChanged(self.token);
        if let Some(session) = &self.session {
            let _ = session.Close();
        }
        let _ = self.device.Close();
    }
}

struct Service(GattDeviceService);

impl Service {
    fn open(device: &BluetoothLEDevice, id: &str, mode: BluetoothCacheMode) -> Outcome<Self> {
        let found = device.GetGattServicesForUuidWithCacheModeAsync(guid(id), mode)?.join()?;
        check(found.Status()?)?;
        let services = found.Services()?;
        if services.Size()? == 0 {
            return Err(Trouble::Mute);
        }
        let service = Self(services.GetAt(0)?);
        match service.0.OpenAsync(GattSharingMode::SharedReadAndWrite)?.join()? {
            GattOpenStatus::Success | GattOpenStatus::AlreadyOpened => Ok(service),
            GattOpenStatus::SharingViolation | GattOpenStatus::AccessDenied => Err(Trouble::Busy),
            _ => Err(Trouble::Asleep),
        }
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.0.Close();
    }
}

fn bytes(buffer: &IBuffer) -> Result<Vec<u8>, Error> {
    let reader = DataReader::FromBuffer(buffer)?;
    let mut data = vec![0; reader.UnconsumedBufferLength()? as usize];
    reader.ReadBytes(&mut data)?;
    Ok(data)
}

/// Follows what the remote sends on one channel. Windows stops reporting as
/// soon as nobody has the object of the channel any more, so this keeps it.
struct Following {
    channel: GattCharacteristic,
    token: i64,
}

impl Following {
    fn new(channel: GattCharacteristic, to: queue::Sender<Packet>, kind: fn(Vec<u8>) -> Packet) -> Outcome<Self> {
        let token = channel.ValueChanged(&TypedEventHandler::new(
            move |_, event: windows::core::Ref<GattValueChangedEventArgs>| {
                if let Some(event) = event.as_ref()
                    && let Ok(data) = event.CharacteristicValue().and_then(|b| bytes(&b))
                {
                    let _ = to.send(kind(data));
                }
                Ok(())
            },
        ))?;
        let following = Self { channel, token };
        let notify = GattClientCharacteristicConfigurationDescriptorValue::Notify;
        check(following.channel.WriteClientCharacteristicConfigurationDescriptorAsync(notify)?.join()?)?;
        Ok(following)
    }
}

impl Drop for Following {
    fn drop(&mut self) {
        let _ = self.channel.RemoveValueChanged(self.token);
    }
}

/// Take what the remote hears until somebody sets `stop`.
pub fn serve(address: u64, signals: &mpsc::Sender<Signal>, stop: &AtomicBool) {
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
        let link = match Link::open(address) {
            Ok(link) if link.is_paired() => link,
            Ok(_) => {
                told.state("未配对");
                rest(10);
                continue;
            }
            Err(e) => {
                debug!("remote: {e}");
                told.state("蓝牙不可用");
                rest(5);
                continue;
            }
        };
        let mut seen = Instant::now();
        while !over() && seen.elapsed() < ANEW {
            if !link.is_connected() {
                told.state("等待唤醒");
                link.wait();
                continue;
            }
            seen = Instant::now();
            if told.state != NO_VOICE {
                told.state("正在连接");
            }
            match talk(&link, signals, &mut told, &over) {
                Ok(()) => logged.clear(),
                Err(Trouble::Asleep) => rest(1),
                Err(Trouble::Busy) => {
                    told.state("被其他程序占用");
                    rest(3);
                }
                Err(Trouble::Mute) => {
                    told.state(NO_VOICE);
                    rest(30);
                }
                Err(Trouble::Other(e)) => {
                    let text = e.to_string();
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

/// Everything that is open while the remote is there.
struct Open<'a> {
    link: &'a Link,
    write: GattCharacteristic,
    signals: &'a mpsc::Sender<Signal>,
}

impl Channel for Open<'_> {
    type Error = Trouble;

    fn send(&self, data: &[u8]) -> Outcome<()> {
        let writer = DataWriter::new()?;
        writer.WriteBytes(data)?;
        let (data, how) = (writer.DetachBuffer()?, GattWriteOption::WriteWithoutResponse);
        check(self.write.WriteValueWithOptionAsync(&data, how)?.join()?)
    }

    fn is_connected(&self) -> bool {
        self.link.is_connected()
    }

    /// It takes a moment, and nobody should have to wait for it.
    fn ask_charge(&self) {
        let (device, signals) = (self.link.device.clone(), self.signals.clone());
        std::thread::spawn(move || {
            if let Some(level) = battery(&device) {
                let _ = signals.blocking_send(Signal::Battery(Some(level)));
            }
        });
    }
}

/// Exchange voice messages until the remote goes to sleep.
fn talk(link: &Link, signals: &mpsc::Sender<Signal>, told: &mut Told, over: &dyn Fn() -> bool) -> Outcome<()> {
    let service = Service::open(&link.device, atvv::SERVICE, BluetoothCacheMode::Uncached)?;
    let found = service.0.GetCharacteristicsWithCacheModeAsync(BluetoothCacheMode::Uncached)?.join()?;
    check(found.Status()?)?;
    let channel = |id: &str| -> Outcome<GattCharacteristic> {
        let id = guid(id);
        let mut channels = found.Characteristics()?.into_iter();
        channels.find(|c| c.Uuid() == Ok(id)).ok_or_else(|| failure("the remote lacks a channel for speech"))
    };
    let open = Open { link, write: channel(atvv::WRITE)?, signals };
    let (packets, waiting) = queue::channel();
    let _audio = Following::new(channel(atvv::AUDIO)?, packets.clone(), Packet::Audio)?;
    let _control = Following::new(channel(atvv::CONTROL)?, packets, Packet::Control)?;
    Ok(converse(&open, &waiting, told, over)?)
}

/// The charge of the remote in percent, if it tells.
fn battery(device: &BluetoothLEDevice) -> Option<u8> {
    let service = Service::open(device, BATTERY, BluetoothCacheMode::Cached).ok()?;
    let asked = service.0.GetCharacteristicsForUuidWithCacheModeAsync(guid(BATTERY_LEVEL), BluetoothCacheMode::Cached);
    let level = asked.ok()?.join().ok()?.Characteristics().ok()?.GetAt(0).ok()?;
    let answer = level.ReadValueWithCacheModeAsync(BluetoothCacheMode::Uncached).ok()?.join().ok()?;
    bytes(&answer.Value().ok()?).ok()?.first().copied().filter(|percent| *percent <= 100)
}
