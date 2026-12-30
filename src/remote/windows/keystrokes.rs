//! Keys as the keystrokes that Windows makes of them, for remotes this program
//! may not read itself. Windows does not let a program keep a keyboard to
//! itself, so they reach the window in front as well.

use std::sync::atomic::{AtomicBool, Ordering};

use log::debug;
use parking_lot::Mutex;
use tokio::sync::mpsc;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::{
    GetRawInputData, GetRawInputDeviceInfoW, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT,
    RIDEV_INPUTSINK, RIDI_DEVICENAME, RIM_TYPEKEYBOARD, RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Result, w};

use super::super::Signal;

/// Name of a key as it appears in saved mappings, which use Linux names.
fn name(key: VIRTUAL_KEY) -> Option<&'static str> {
    Some(match key {
        VK_UP => "KEY_UP",
        VK_DOWN => "KEY_DOWN",
        VK_LEFT => "KEY_LEFT",
        VK_RIGHT => "KEY_RIGHT",
        VK_RETURN => "KEY_ENTER",
        VK_ESCAPE => "KEY_ESC",
        VK_BROWSER_BACK => "KEY_BACK",
        VK_BACK => "KEY_BACKSPACE",
        VK_HOME => "KEY_HOME",
        VK_BROWSER_HOME => "KEY_HOMEPAGE",
        VK_APPS => "KEY_COMPOSE",
        VK_F5 => "KEY_F5",
        VK_F24 => "KEY_F24",
        VK_OEM_3 => "KEY_GRAVE",
        VK_PRIOR => "KEY_PAGEUP",
        VK_NEXT => "KEY_PAGEDOWN",
        VK_BROWSER_SEARCH => "KEY_SEARCH",
        VK_MEDIA_PLAY_PAUSE => "KEY_PLAYPAUSE",
        VK_MEDIA_NEXT_TRACK => "KEY_NEXTSONG",
        VK_MEDIA_PREV_TRACK => "KEY_PREVIOUSSONG",
        VK_MEDIA_STOP => "KEY_STOP",
        _ => return None,
    })
}

/// Remotes and who wants their keys. Windows allows one listener per
/// program, so all of them share it.
static ROUTES: Mutex<Vec<(String, mpsc::Sender<Signal>)>> = Mutex::new(Vec::new());
static RUNNING: AtomicBool = AtomicBool::new(false);

/// The path of a Bluetooth keyboard contains the address of its device.
fn owner(device: HANDLE) -> Option<mpsc::Sender<Signal>> {
    let mut size = 0u32;
    // SAFETY: the first call only asks for the length of the name.
    unsafe { GetRawInputDeviceInfoW(Some(device), RIDI_DEVICENAME, None, &mut size) };
    let mut text = vec![0u16; size as usize + 1];
    // SAFETY: the buffer holds as many characters as announced.
    let count =
        unsafe { GetRawInputDeviceInfoW(Some(device), RIDI_DEVICENAME, Some(text.as_mut_ptr().cast()), &mut size) };
    if count == u32::MAX {
        return None;
    }
    let path = String::from_utf16_lossy(&text).to_ascii_lowercase();
    ROUTES.lock().iter().find(|(address, _)| path.contains(address)).map(|(_, signals)| signals.clone())
}

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: the default treatment of a message this program ignores.
    unsafe { DefWindowProcW(window, message, w, l) }
}

/// Somebody wants the keys of a remote for as long as this lives.
pub struct Route {
    address: String,
    signals: mpsc::Sender<Signal>,
}

/// Hand out the keystrokes of the remote with this address.
pub fn follow(address: &str, signals: &mpsc::Sender<Signal>) -> Route {
    ROUTES.lock().push((address.to_string(), signals.clone()));
    if !RUNNING.swap(true, Ordering::SeqCst) {
        std::thread::spawn(|| {
            if let Err(e) = serve() {
                debug!("remote keys: {e}");
            }
            RUNNING.store(false, Ordering::SeqCst);
        });
    }
    Route { address: address.to_string(), signals: signals.clone() }
}

impl Drop for Route {
    fn drop(&mut self) {
        ROUTES.lock().retain(|(known, sender)| *known != self.address || !sender.same_channel(&self.signals));
    }
}

/// Hand out keys until nobody wants them any more.
fn serve() -> Result<()> {
    // SAFETY: a hidden window for messages, used on this thread only.
    let window = unsafe {
        let module = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: module.into(),
            lpszClassName: w!("InkstandKeys"),
            ..Default::default()
        };
        RegisterClassW(&class);
        CreateWindowExW(
            Default::default(),
            w!("InkstandKeys"),
            w!(""),
            Default::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(module.into()),
            None,
        )?
    };
    let keyboard = RAWINPUTDEVICE { usUsagePage: 1, usUsage: 6, dwFlags: RIDEV_INPUTSINK, hwndTarget: window };
    // SAFETY: the structure describes itself with its size.
    unsafe { RegisterRawInputDevices(&[keyboard], size_of::<RAWINPUTDEVICE>() as u32)? };
    let mut held: Option<&str> = None;
    while !ROUTES.lock().is_empty() {
        let mut message = MSG::default();
        // SAFETY: wait for input for a while, then look at the messages.
        let any = unsafe {
            MsgWaitForMultipleObjects(None, false, 500, QS_ALLINPUT);
            PeekMessageW(&mut message, Some(window), 0, 0, PM_REMOVE).as_bool()
        };
        if !any {
            continue;
        }
        if message.message != WM_INPUT {
            // SAFETY: ordinary message handling.
            unsafe { DispatchMessageW(&message) };
            continue;
        }
        let mut input = RAWINPUT::default();
        let mut size = size_of::<RAWINPUT>() as u32;
        // SAFETY: the buffer is as large as announced.
        let read = unsafe {
            GetRawInputData(
                HRAWINPUT(message.lParam.0 as _),
                RID_INPUT,
                Some((&raw mut input).cast()),
                &mut size,
                size_of::<RAWINPUTHEADER>() as u32,
            )
        };
        if read == u32::MAX || input.header.dwType != RIM_TYPEKEYBOARD.0 {
            continue;
        }
        let Some(signals) = owner(input.header.hDevice) else { continue };
        // SAFETY: the type was checked above.
        let key = unsafe { input.data.keyboard };
        let Some(name) = name(VIRTUAL_KEY(key.VKey)) else { continue };
        let value = if key.Flags as u32 & RI_KEY_BREAK != 0 {
            held = None;
            0
        } else if held.replace(name) == Some(name) {
            2
        } else {
            1
        };
        let _ = signals.blocking_send(Signal::Key(name.to_string(), value));
    }
    // SAFETY: the window belongs to this thread.
    unsafe { DestroyWindow(window) }
}
