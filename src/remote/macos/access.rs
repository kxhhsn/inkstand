//! The two permissions that macOS wants for a remote: Bluetooth for its
//! speech, and “input monitoring” for its keys. They belong to the signature
//! of the program, see `scripts/package_macos.sh`.

use std::process::Command;

use objc2_core_bluetooth::{CBManager, CBManagerAuthorization};

use super::voice;
use crate::util::{Res, service};

/// Reading input that is meant for other programs as well.
const LISTEN: u32 = 1;
const GRANTED: u32 = 0;
const NOT_ASKED: u32 = 2;
const PRIVACY: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_";

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOHIDCheckAccess(kind: u32) -> u32;
    fn IOHIDRequestAccess(kind: u32) -> bool;
}

fn keys() -> u32 {
    // SAFETY: only asks.
    unsafe { IOHIDCheckAccess(LISTEN) }
}

pub fn may_read_keys() -> bool {
    keys() == GRANTED
}

fn bluetooth() -> CBManagerAuthorization {
    // SAFETY: only asks.
    unsafe { CBManager::authorization_class() }
}

pub fn may_talk() -> bool {
    bluetooth() == CBManagerAuthorization::AllowedAlways
}

pub fn was_asked_to_talk() -> bool {
    bluetooth() != CBManagerAuthorization::NotDetermined
}

fn open_settings(page: &str) {
    let _ = Command::new("/usr/bin/open").arg(format!("{PRIVACY}{page}")).status();
}

/// Ask the user for what is missing, one after the other. The system asks once
/// for each. After that, only its settings can change the answer.
pub async fn request() -> Res<()> {
    let ask = || {
        if !was_asked_to_talk() {
            voice::ask_permission();
        } else if !may_talk() {
            return open_settings("Bluetooth");
        }
        match keys() {
            GRANTED => {}
            // SAFETY: shows a question of the system, which waits by itself.
            NOT_ASKED => drop(unsafe { IOHIDRequestAccess(LISTEN) }),
            _ => open_settings("ListenEvent"),
        }
    };
    match tokio::task::spawn_blocking(ask).await {
        Ok(()) => Ok(()),
        Err(_) => service("无法请求权限，请在“系统设置 → 隐私与安全性”中允许砚屏使用“蓝牙”与“输入监控”。"),
    }
}
