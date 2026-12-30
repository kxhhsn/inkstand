//! Remotes on macOS: Core Bluetooth for speech, and the input device that the
//! system makes of a remote for its keys. Both know it by the same identity,
//! which this Mac has given it instead of telling its address.

mod access;
mod keys;
mod voice;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::sync::mpsc;

use super::{Paired, Signal};
use crate::util::{Res, service};

pub use access::request;
pub use keys::give_all_back;

/// Remotes that talk, by maker and model. Whether others do can only be asked
/// with the permission for Bluetooth.
const TALKERS: [(i64, i64); 1] = [(0x2717, 0x32b8)];

/// Keyboards and mice of the Mac itself have one of these makers.
const APPLE: [i64; 2] = [0x4c, 0x5ac];

/// Remotes that are connected right now. macOS does not tell of others.
pub async fn paired() -> Res<Vec<Paired>> {
    let list = || {
        let talkers = if access::may_talk() { voice::talkers() } else { Vec::new() };
        let mut found: Vec<Paired> = keys::present()
            .into_iter()
            .filter(|device| device.wireless && !APPLE.contains(&device.vendor))
            .map(|device| {
                let voice = TALKERS.contains(&(device.vendor, device.product))
                    || talkers.iter().any(|(identity, _)| *identity == device.identity);
                let keyboard = !voice;
                Paired { address: device.identity, name: device.name, connected: true, voice, keyboard }
            })
            .collect();
        for (address, name) in talkers {
            if !found.iter().any(|known| known.address == address) {
                found.push(Paired { address, name, connected: true, voice: true, keyboard: false });
            }
        }
        found.sort_by(|a, b| b.voice.cmp(&a.voice).then_with(|| a.name.cmp(&b.name)));
        found.dedup_by(|a, b| a.address == b.address);
        found
    };
    match tokio::task::spawn_blocking(list).await {
        Ok(found) => Ok(found),
        Err(_) => service("无法读取蓝牙设备，请确认系统蓝牙已打开。"),
    }
}

/// Ends the threads when the task that waits for them is dropped.
struct Stop(Arc<AtomicBool>);

impl Drop for Stop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

pub async fn run(identity: &str, signals: &mpsc::Sender<Signal>) {
    let stop = Arc::new(AtomicBool::new(false));
    let _guard = Stop(stop.clone());
    for serve in [voice::serve, keys::serve] {
        let (identity, signals, stop) = (identity.to_string(), signals.clone(), stop.clone());
        std::thread::spawn(move || serve(&identity, &signals, &stop));
    }
    std::future::pending::<()>().await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn nothing_is_asked_of_the_user_to_list_remotes() {
        // Whoever wants the permission has to press the button for it.
        let asked = access::was_asked_to_talk();
        for remote in paired().await.unwrap() {
            assert!(remote.connected && remote.voice != remote.keyboard, "{remote:?}");
        }
        assert_eq!(access::was_asked_to_talk(), asked);
    }
}
