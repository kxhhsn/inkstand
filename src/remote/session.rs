//! The exchange with a remote over its open voice channel, for systems where
//! a thread waits for what Bluetooth brings (Windows and macOS).

use std::sync::mpsc as queue;
use std::time::{Duration, Instant};

use log::{debug, info};
use tokio::sync::mpsc;

use super::Signal;
use super::atvv::{self, Event, Receiver};

/// How often to look whether the remote is there and still wanted.
pub const LOOK: Duration = Duration::from_millis(500);
const ANSWER: Duration = Duration::from_secs(8);
const CHARGE_EVERY: Duration = Duration::from_secs(3600);
/// Right after some use the charge reads lower than it is, so the first value
/// is soon replaced.
const CHARGE_SOON: Duration = Duration::from_secs(120);

/// What the remote sent, by the channel it came through.
pub enum Packet {
    Audio(Vec<u8>),
    Control(Vec<u8>),
}

/// An open voice channel, as the system offers it.
pub trait Channel {
    type Error;
    fn send(&self, data: &[u8]) -> Result<(), Self::Error>;
    fn is_connected(&self) -> bool;
    /// Ask for the charge of the remote. It is told later, if at all.
    fn ask_charge(&self);
}

/// Why an exchange ended although the remote was there and wanted.
#[derive(Debug, PartialEq)]
pub enum Broken<E> {
    Remote(&'static str),
    Channel(E),
}

/// Tells the page how the connection is, each state once.
pub struct Told<'a> {
    signals: &'a mpsc::Sender<Signal>,
    pub state: &'static str,
}

impl<'a> Told<'a> {
    pub fn new(signals: &'a mpsc::Sender<Signal>) -> Self {
        Self { signals, state: "" }
    }

    pub fn state(&mut self, state: &'static str) {
        if std::mem::replace(&mut self.state, state) != state {
            let _ = self.signals.blocking_send(Signal::Connection(state));
        }
    }
}

/// How the sound of a recording arrived, for the log.
struct Flow {
    begun: Instant,
    first: Option<Duration>,
    last: Instant,
    pause: Duration,
    packets: u32,
}

impl Flow {
    fn new(now: Instant) -> Self {
        Self { begun: now, first: None, last: now, pause: Duration::ZERO, packets: 0 }
    }

    fn packet(&mut self, now: Instant) {
        match self.first {
            None => self.first = Some(now - self.begun),
            Some(_) => self.pause = self.pause.max(now - self.last),
        }
        self.last = now;
        self.packets += 1;
    }

    fn tell(&self) {
        debug!(
            "speech: {} packets in {:.1} s, the first after {} ms, longest pause {} ms",
            self.packets,
            (self.last - self.begun).as_secs_f32(),
            self.first.unwrap_or_default().as_millis(),
            self.pause.as_millis()
        );
    }
}

/// Exchange voice messages until the remote is gone or not wanted any more.
pub fn converse<C: Channel>(
    channel: &C, packets: &queue::Receiver<Packet>, told: &mut Told, over: &dyn Fn() -> bool,
) -> Result<(), Broken<C::Error>> {
    let signals = told.signals;
    channel.send(atvv::GET_CAPABILITIES).map_err(Broken::Channel)?;
    let mut receiver = Receiver::default();
    let mut flow: Option<Flow> = None;
    let begun = Instant::now();
    let (mut ask_charge, mut pause) = (begun, CHARGE_SOON);
    let result = 'talk: loop {
        if over() {
            break Ok(());
        }
        let patience = receiver.deadline().map_or(LOOK, |at| at.saturating_duration_since(Instant::now()).min(LOOK));
        let mut events = match packets.recv_timeout(patience) {
            Ok(Packet::Audio(data)) => {
                let now = Instant::now();
                if let Some(flow) = &mut flow {
                    flow.packet(now);
                }
                receiver.audio(&data, now)
            }
            Ok(Packet::Control(data)) => match receiver.control(&data, Instant::now()) {
                Ok(events) => events,
                Err(e) => break Err(Broken::Remote(e)),
            },
            Err(_) if !channel.is_connected() => break Ok(()),
            Err(_) if !receiver.is_ready() && begun.elapsed() > ANSWER => {
                break Err(Broken::Remote("the remote did not answer"));
            }
            Err(_) => Vec::new(),
        };
        // Sound may come without a pause, so this does not wait for one.
        events.extend(receiver.tick(Instant::now()));
        for event in events {
            match event {
                Event::Ready => {
                    info!("遥控器已连接");
                    told.state("已连接");
                }
                // A recording that has begun still has to be ended below.
                Event::Command(data) => {
                    if let Err(e) = channel.send(&data) {
                        break 'talk Err(Broken::Channel(e));
                    }
                }
                event => {
                    match event {
                        Event::Started => flow = Some(Flow::new(Instant::now())),
                        Event::Complete(_) | Event::Aborted => {
                            if let Some(flow) = flow.take() {
                                flow.tell();
                            }
                        }
                        _ => {}
                    }
                    let _ = signals.blocking_send(Signal::Voice(event));
                }
            }
        }
        if receiver.is_ready() && !receiver.is_recording() && Instant::now() >= ask_charge {
            ask_charge = Instant::now() + std::mem::replace(&mut pause, CHARGE_EVERY);
            channel.ask_charge();
        }
    };
    for event in receiver.disconnect() {
        let _ = signals.blocking_send(Signal::Voice(event));
    }
    result
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    /// A remote that plays its part: `answers` are sent for each message.
    struct Pretended {
        to: queue::Sender<Packet>,
        sent: RefCell<Vec<Vec<u8>>>,
        broken: Cell<bool>,
        there: Cell<bool>,
        charge: Cell<u32>,
    }

    impl Channel for Pretended {
        type Error = &'static str;

        fn send(&self, data: &[u8]) -> Result<(), &'static str> {
            if self.broken.get() {
                return Err("out of reach");
            }
            self.sent.borrow_mut().push(data.to_vec());
            if data == atvv::GET_CAPABILITIES {
                // As a real Xiaomi remote answers.
                let _ = self.to.send(Packet::Control(vec![0x0b, 1, 0, 2, 3, 0, 0x78, 0, 0]));
            }
            Ok(())
        }

        fn is_connected(&self) -> bool {
            self.there.get()
        }

        fn ask_charge(&self) {
            self.charge.set(self.charge.get() + 1);
        }
    }

    fn remote() -> (Pretended, queue::Sender<Packet>, queue::Receiver<Packet>) {
        let (to, from) = queue::channel();
        let there = Cell::new(true);
        let made = Pretended {
            to: to.clone(),
            sent: RefCell::default(),
            broken: Cell::default(),
            there,
            charge: Cell::default(),
        };
        (made, to, from)
    }

    fn told(signals: &mut mpsc::Receiver<Signal>) -> Vec<String> {
        let name = |signal: Signal| match signal {
            Signal::Voice(Event::Complete(pcm)) => format!("complete {}", pcm.len()),
            Signal::Voice(event) => format!("{event:?}"),
            Signal::Connection(state) => state.to_string(),
            other => format!("{other:?}"),
        };
        std::iter::from_fn(|| signals.try_recv().ok()).map(name).collect()
    }

    #[test]
    fn speech_arrives_from_the_press_to_the_release() {
        let (remote, to, from) = remote();
        let (sender, mut signals) = mpsc::channel(64);
        for packet in [vec![0x04, 3, 2, 0x39], vec![0x00, 2]] {
            if packet[0] == 0 {
                (0..4).for_each(|_| drop(to.send(Packet::Audio(vec![0x77; 120]))));
            }
            to.send(Packet::Control(packet)).unwrap();
        }
        // The answer to the first message has to come before all of it.
        let (first, rest) = queue::channel();
        let relay = Pretended { to: first.clone(), ..remote };
        relay.send(atvv::GET_CAPABILITIES).unwrap();
        from.try_iter().for_each(|packet| drop(first.send(packet)));
        let begun = Instant::now();
        let over = || begun.elapsed() > Duration::from_millis(700);
        assert_eq!(converse(&relay, &rest, &mut Told::new(&sender), &over), Ok(()));
        // Four packets with 240 samples each, of two bytes.
        assert_eq!(told(&mut signals), ["已连接", "Started", "complete 1920"]);
        assert_eq!(relay.charge.get(), 1);
    }

    #[test]
    fn a_recording_ends_when_the_remote_is_gone_or_cannot_be_reached() {
        for gone in [true, false] {
            let (remote, to, from) = remote();
            let (sender, mut signals) = mpsc::channel(64);
            remote.send(atvv::GET_CAPABILITIES).unwrap();
            to.send(Packet::Control(vec![0x04, 3, 2, 1])).unwrap();
            let looks = Cell::new(0);
            let over = || {
                looks.set(looks.get() + 1);
                // The first message has been sent by now.
                if looks.get() == 4 {
                    remote.there.set(!gone);
                    remote.broken.set(!gone);
                    if !gone {
                        // It asks for the microphone, which cannot be answered.
                        to.send(Packet::Control(vec![0x08])).unwrap();
                    }
                }
                false
            };
            let end = converse(&remote, &from, &mut Told::new(&sender), &over);
            assert_eq!(end, if gone { Ok(()) } else { Err(Broken::Channel("out of reach")) });
            assert_eq!(told(&mut signals), ["已连接", "Started", "Aborted"]);
        }
    }

    #[test]
    fn a_state_is_told_once() {
        let (sender, mut signals) = mpsc::channel(8);
        let mut page = Told::new(&sender);
        for state in ["等待唤醒", "等待唤醒", "正在连接", "等待唤醒"] {
            page.state(state);
        }
        assert_eq!(told(&mut signals), ["等待唤醒", "正在连接", "等待唤醒"]);
    }
}
