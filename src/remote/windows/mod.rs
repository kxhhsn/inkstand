//! Remotes on Windows: speech through the system's Bluetooth interface, and
//! keys either from the remote itself or as the keystrokes of a keyboard.

pub mod driver;
mod keystrokes;
mod reports;
mod voice;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use log::debug;
use tokio::sync::mpsc;
use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothLEDevice};
use windows::Devices::Enumeration::DeviceInformation;
use windows::core::Result;

use super::{KeyState, Paired, Signal};
use crate::util::{Fail, Res};

/// Kinds of devices as Bluetooth numbers them: those for input, and among
/// them keyboards and mice.
const INPUT: u16 = 15;
const KEYBOARD_OR_MOUSE: [u16; 2] = [1, 2];

fn number(address: &str) -> Option<u64> {
    u64::from_str_radix(&address.replace([':', '-'], ""), 16).ok()
}

/// An address as it appears in the names of devices.
fn plain(address: u64) -> String {
    format!("{address:012x}")
}

fn written(address: u64) -> String {
    let bytes = address.to_be_bytes();
    bytes[2..].iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}

pub async fn paired() -> Res<Vec<Paired>> {
    let list = || -> Result<Vec<Paired>> {
        let selector = BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)?;
        let mut found = Vec::new();
        for about in DeviceInformation::FindAllAsyncAqsFilter(&selector)?.join()? {
            let Ok(device) = BluetoothLEDevice::FromIdAsync(&about.Id()?)?.join() else { continue };
            let kind = device.Appearance().and_then(|a| Ok((a.Category()?, a.SubCategory()?)));
            let voice = voice::is_offered(&device);
            found.push(Paired {
                address: written(device.BluetoothAddress()?),
                name: device.Name()?.to_string(),
                connected: device.ConnectionStatus()? == BluetoothConnectionStatus::Connected,
                voice,
                keyboard: !voice && kind.is_ok_and(|(kind, more)| kind == INPUT && KEYBOARD_OR_MOUSE.contains(&more)),
            });
        }
        found.sort_by(|a, b| b.voice.cmp(&a.voice).then_with(|| a.name.cmp(&b.name)));
        Ok(found)
    };
    let failed = || Fail::Service("无法读取蓝牙设备，请确认系统蓝牙已打开。".into());
    match tokio::task::spawn_blocking(list).await {
        Ok(Ok(found)) => Ok(found),
        Ok(Err(e)) => {
            debug!("bluetooth: {e}");
            Err(failed())
        }
        Err(_) => Err(failed()),
    }
}

/// Ends the threads when the task that waits for them is dropped.
struct Stop(Arc<AtomicBool>);

impl Drop for Stop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

pub async fn run(address: &str, signals: &mpsc::Sender<Signal>) {
    let Some(address) = number(address) else { return };
    let stop = Arc::new(AtomicBool::new(false));
    let _guard = Stop(stop.clone());
    for serve in [voice::serve, keys] {
        let (signals, stop) = (signals.clone(), stop.clone());
        std::thread::spawn(move || serve(address, &signals, &stop));
    }
    std::future::pending::<()>().await;
}

/// Hand out the keys of a remote, whichever way is open.
fn keys(address: u64, signals: &mpsc::Sender<Signal>, stop: &AtomicBool) {
    let address = plain(address);
    let _route = keystrokes::follow(&address, signals);
    let mut told = None;
    while !stop.load(Ordering::Relaxed) {
        let state = match driver::is_ours(&address) {
            None => KeyState::Missing,
            Some(true) => KeyState::Taken,
            Some(false) => KeyState::Shared,
        };
        if told.replace(state) != Some(state) && signals.blocking_send(Signal::Keys(state)).is_err() {
            return;
        }
        if state == KeyState::Taken {
            reports::read(&address, signals, stop);
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}
