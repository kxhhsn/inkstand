//! A new firmware for a screen over the network.
//!
//! The screen learns with the answer to its next request that there is one,
//! and fetches it from here piece by piece. It starts it only if the signature
//! in front of it is right, and it goes back to the present one if the new one
//! does not get a picture from here within three minutes. So all that is known
//! here is what the screen asks for, and which version it has afterwards.

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Bytes;
use log::{info, warn};

use super::{Firmware, Image, Job, Phase};
use crate::util::{Fail, Res, input};

/// What a screen gets at once.
const PIECE: usize = 64 * 1024;
/// So often it may begin, because somebody may have switched it off meanwhile.
const BEGINNINGS: u8 = 3;
/// How long a screen may be silent until it begins, between two pieces, and
/// until it is back.
const SILENCE: Duration = Duration::from_secs(60);
const RETURN: Duration = Duration::from_secs(300);

/// A firmware on its way to a screen.
pub struct Offer {
    screen: String,
    /// The version the screen has, and the one it gets.
    from: String,
    version: String,
    /// The signature and the program behind it.
    data: Bytes,
    begun: u8,
    /// When the screen was heard of last.
    heard: Instant,
}

impl Firmware {
    /// Update a screen, given with the firmware it has, in the background.
    pub fn update_screen(self: &Arc<Self>, mirror: String, screen: (String, String), version: &str) -> Res<()> {
        let ((screen, from), version) = (screen, version.to_string());
        self.begin(Job {
            phase: Phase::Downloading,
            version: version.clone(),
            screen: screen.clone(),
            ..Job::default()
        })?;
        let me = self.clone();
        tokio::spawn(async move {
            let ready = async {
                let (image, signature) = me.fetch(&mirror, &version).await?;
                let unsigned = || Fail::Service(format!("固件 {version} 没有签名，只能用 USB 安装。"));
                Ok::<_, Fail>((image, signature.ok_or_else(unsigned)?))
            };
            match ready.await {
                Ok((image, signature)) => me.offer(&screen, &from, &version, &image, &signature),
                Err(e) => me.fail(&e.to_string()),
            }
        });
        Ok(())
    }

    /// Have a firmware ready for a screen.
    pub fn offer(self: &Arc<Self>, screen: &str, from: &str, version: &str, image: &Image, signature: &[u8]) {
        let (screen, from, version) = (screen.to_string(), from.to_string(), version.to_string());
        let data = Bytes::from([signature, image.program()].concat());
        let job =
            Job { phase: Phase::Connecting, version: version.clone(), screen: screen.clone(), ..Default::default() };
        self.update(|now| *now = job);
        *self.offer.lock() = Some(Offer { screen, from, version, data, begun: 0, heard: Instant::now() });
        // The screen waits for an answer, and gets it now.
        (self.changed)();
        let me = self.clone();
        tokio::spawn(async move {
            while me.is_expected() {
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        });
    }

    /// Give up on a screen that stays away for too long. False at the end.
    fn is_expected(&self) -> bool {
        let Some(silent) = self.offer.lock().as_ref().map(|offer| offer.heard.elapsed()) else { return false };
        let (patience, message) = match self.job.lock().phase {
            Phase::Restarting => (RETURN, "屏幕没有重新连接，请查看它显示的内容。"),
            Phase::Writing => (SILENCE, "传输中断，请检查 Wi-Fi 信号后再试。原来的固件不受影响。"),
            _ => (SILENCE, "屏幕没有回应，请确认它已开机并连接 Wi-Fi。"),
        };
        if silent < patience {
            return true;
        }
        self.fail(message);
        false
    }

    /// The version this screen is about to get, as long as it has not all of
    /// it.
    pub fn waiting_for(&self, screen: &str) -> Option<String> {
        let offer = self.offer.lock();
        let offer = offer.as_ref().filter(|offer| offer.screen == screen)?;
        (self.job.lock().phase != Phase::Restarting).then(|| offer.version.clone())
    }

    /// The next piece for a screen, and the size of the whole.
    pub fn piece(&self, screen: &str, from: usize) -> Option<(Bytes, usize)> {
        let (piece, size) = {
            let mut offer = self.offer.lock();
            let offer = offer.as_mut().filter(|offer| offer.screen == screen && from < offer.data.len())?;
            offer.begun += (from == 0) as u8;
            if offer.begun > BEGINNINGS {
                return None;
            }
            offer.heard = Instant::now();
            (offer.data.slice(from..(from + PIECE).min(offer.data.len())), offer.data.len())
        };
        let last = from + piece.len() == size;
        self.update(|job| {
            (job.phase, job.percent) =
                if last { (Phase::Restarting, 100) } else { (Phase::Writing, (from * 100 / size) as u8) }
        });
        Some((piece, size))
    }

    /// A screen asks for a picture. It tells which firmware it has, and why it
    /// did not take the new one.
    pub fn seen(&self, screen: &str, firmware: &str, problem: &str) {
        let (from, version) = {
            let offer = self.offer.lock();
            let Some(offer) = offer.as_ref().filter(|offer| offer.screen == screen) else { return };
            (offer.from.clone(), offer.version.clone())
        };
        if firmware == version {
            info!("屏幕的固件已更新到 {version}。");
            *self.offer.lock() = None;
            return self.update(|job| {
                (job.phase, job.percent, job.message) = (Phase::Done, 100, format!("固件已更新到 {version}。"));
            });
        }
        let message = match problem {
            "battery" => "电量不足 30%，请接上电源后再试。".into(),
            "network" => "传输中断，请检查 Wi-Fi 信号后再试。".into(),
            "memory" => "屏幕无法写入新固件，请用 USB 更新。".into(),
            "foreign" => "新固件没有通过核对，没有安装。".into(),
            // It has all of it and comes back with the old one.
            _ if self.job.lock().phase == Phase::Restarting => {
                format!("新固件没有正常工作，屏幕已自动恢复到 {from}。")
            }
            _ => return,
        };
        self.fail(&message);
    }

    fn fail(&self, message: &str) {
        warn!("屏幕的固件没有更新：{message}");
        *self.offer.lock() = None;
        self.update(|job| (job.phase, job.message) = (Phase::Failed, message.to_string()));
    }

    /// Only one firmware is on its way at a time, whichever way it takes.
    pub(super) fn begin(&self, wanted: Job) -> Res<()> {
        {
            let mut job = self.job.lock();
            if job.phase.is_running() {
                return input(if job.screen.is_empty() {
                    "正在刷写，请等它完成。"
                } else {
                    "正在通过 Wi-Fi 更新屏幕的固件，请等它完成。"
                });
            }
            *job = wanted;
        }
        (self.changed)();
        Ok(())
    }
}

/// A signature as it stands in the index.
pub fn signature(text: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.decode(text).ok().filter(|signature| signature.len() == 256)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signature_has_its_size() {
        use base64::Engine;
        let text = |size: usize| base64::engine::general_purpose::STANDARD.encode(vec![5; size]);
        assert_eq!(signature(&text(256)), Some(vec![5; 256]));
        assert!([&text(255), "", "?"].into_iter().all(|bad| signature(bad).is_none()));
    }
}
