//! Who gets the keys of a remote: Windows or this program.
//!
//! Windows takes a remote for a keyboard. For three of its keys, back and
//! both of the volume, it has no keystroke, so they get lost. All others also
//! reach the window in front, and nobody else may read the remote.
//!
//! Therefore the part of the remote that is the keyboard is given to a driver
//! of Windows itself that does nothing, called “Generic UMPass device”. From
//! then on the remote is no keyboard any more, and an ordinary program may
//! read what it reports, see `reports.rs`. Bluetooth and speech stay as they
//! are. An administrator has to agree once, which Windows asks for; a remote
//! that is paired again is a keyboard again.

use std::time::Duration;

use log::debug;
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::HumanInterfaceDevice::GUID_DEVINTERFACE_HID;
use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, WAIT_OBJECT_0};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize};
use windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SW_HIDE};
use windows::core::{BOOL, Error, HSTRING, PCWSTR, Result, w};

use crate::util::{Fail, Res, input, service};

/// The driver that does nothing, and the file and class of devices it is in.
const PASSING: &str = "UmPass";
const PASSING_FILE: &str = "umpass.inf";
const PASSING_CLASS: &str = "{4D36E97D-E325-11CE-BFC1-08002BE10318}";
/// What Windows would use itself for something with keys. Not a mouse.
const KEYS: [&str; 3] = ["HID_DEVICE_SYSTEM_KEYBOARD", "HID_DEVICE_SYSTEM_CONSUMER", "HID_DEVICE_SYSTEM_CONTROL"];
/// Words after `remote-driver`, for the part that runs as administrator.
const TAKE: &str = "take";
const GIVE_BACK: &str = "give-back";
/// How that part ends if there was nothing to change.
const NOTHING: u32 = 3;
const LONGEST: Duration = Duration::from_secs(120);

/// A part of an input device that has keys.
struct Part {
    id: HSTRING,
    /// The driver does nothing, so this program can read it.
    ours: bool,
}

/// Texts of which each ends with a zero.
fn texts(buffer: &[u16]) -> impl Iterator<Item = String> {
    buffer.split(|c| *c == 0).filter(|text| !text.is_empty()).map(String::from_utf16_lossy)
}

/// A property of a device, for example the names it is known by.
fn property(device: u32, which: u32) -> Vec<String> {
    let mut size = 0;
    // SAFETY: the first call only asks for the size.
    unsafe { CM_Get_DevNode_Registry_PropertyW(device, which, None, None, &mut size, 0) };
    let mut buffer = vec![0u16; (size as usize).div_ceil(2)];
    // SAFETY: the buffer has the size that is given.
    let found = unsafe {
        CM_Get_DevNode_Registry_PropertyW(device, which, None, Some(buffer.as_mut_ptr().cast()), &mut size, 0)
    };
    if found == CR_SUCCESS { texts(&buffer).collect() } else { Vec::new() }
}

/// The parts with keys of the device with this Bluetooth address, or of all
/// input devices.
fn parts(address: Option<&str>) -> Vec<Part> {
    let filter = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    let mut size = 0;
    // SAFETY: only asks for the size of the list.
    if unsafe { CM_Get_Device_ID_List_SizeW(&mut size, w!("HID"), filter) } != CR_SUCCESS {
        return Vec::new();
    }
    let mut buffer = vec![0u16; size as usize];
    // SAFETY: the buffer knows its own size.
    if unsafe { CM_Get_Device_ID_ListW(w!("HID"), &mut buffer, filter) } != CR_SUCCESS {
        return Vec::new();
    }
    // The name of a Bluetooth device contains its address.
    let wanted = address.map(|a| format!("_{}", a.to_lowercase()));
    let part = |id: String| {
        let id = HSTRING::from(id);
        let mut device = 0;
        // SAFETY: the name comes from Windows and is not kept.
        if unsafe { CM_Locate_DevNodeW(&mut device, &id, CM_LOCATE_DEVNODE_NORMAL) } != CR_SUCCESS {
            return None;
        }
        let keys = property(device, CM_DRP_HARDWAREID).iter().any(|name| KEYS.contains(&name.as_str()));
        let ours = property(device, CM_DRP_SERVICE).iter().any(|name| name.eq_ignore_ascii_case(PASSING));
        keys.then_some(Part { id, ours })
    };
    texts(&buffer)
        .filter(|id| wanted.as_ref().is_none_or(|address| id.to_lowercase().contains(address)))
        .filter_map(part)
        .collect()
}

/// Whether this program can read the keys of a remote itself. `None` if
/// Windows does not know the remote.
pub fn is_ours(address: &str) -> Option<bool> {
    let parts = parts(Some(address));
    (!parts.is_empty()).then(|| parts.iter().all(|part| part.ours))
}

/// Where the parts of a remote can be opened that this program can read.
pub fn places(address: &str) -> Vec<HSTRING> {
    let place = |part: Part| {
        let mut size = 0;
        let present = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
        // SAFETY: only asks for the size of the list.
        unsafe { CM_Get_Device_Interface_List_SizeW(&mut size, &GUID_DEVINTERFACE_HID, &part.id, present) };
        let mut buffer = vec![0u16; size as usize];
        // SAFETY: the buffer knows its own size.
        unsafe { CM_Get_Device_Interface_ListW(&GUID_DEVINTERFACE_HID, &part.id, &mut buffer, present) };
        texts(&buffer).next().map(HSTRING::from)
    };
    parts(Some(address)).into_iter().filter(|part| part.ours).filter_map(place).collect()
}

/// One device as the functions for installing drivers want it.
struct Installing {
    set: HDEVINFO,
    device: SP_DEVINFO_DATA,
}

impl Installing {
    fn open(id: &HSTRING) -> Result<Self> {
        let device = SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
        // SAFETY: an empty list, which is destroyed with this value.
        let mut this = Self { set: unsafe { SetupDiCreateDeviceInfoList(None, None) }?, device };
        // SAFETY: the structure carries its size.
        unsafe { SetupDiOpenDeviceInfoW(this.set, id, None, 0, Some(&mut this.device)) }?;
        Ok(this)
    }

    /// Install a driver, or without one what Windows takes for the best.
    fn install(&self, driver: Option<&SP_DRVINFO_DATA_V2_W>) -> Result<()> {
        let mut restart = BOOL(0);
        let driver = driver.map(std::ptr::from_ref);
        // SAFETY: all of it belongs to this list and lives longer than the call.
        unsafe { DiInstallDevice(None, self.set, &self.device, driver, DIINSTALLDEVICE_FLAGS(0), Some(&mut restart)) }?;
        debug!("driver installed, restart needed: {}", restart.as_bool());
        Ok(())
    }

    /// Find the driver that does nothing. It is made for no device in
    /// particular, so it is chosen like in the list of all drivers of a class.
    fn passing(&mut self) -> Result<SP_DRVINFO_DATA_V2_W> {
        let class: Vec<u8> = PASSING_CLASS.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        let size = size_of::<SP_DEVINSTALL_PARAMS_W>() as u32;
        let mut options = SP_DEVINSTALL_PARAMS_W { cbSize: size, ..Default::default() };
        let mut folder = [0u16; 260];
        // SAFETY: the buffer knows its own size.
        let length = unsafe { GetSystemWindowsDirectoryW(Some(&mut folder)) } as usize;
        let file = folder[..length].iter().copied().chain(r"\INF\".encode_utf16()).chain(PASSING_FILE.encode_utf16());
        let size = size_of::<SP_DRVINFO_DATA_V2_W>() as u32;
        let mut driver = SP_DRVINFO_DATA_V2_W { cbSize: size, ..Default::default() };
        // SAFETY: every structure carries its size and lives longer than the
        // calls, and the path is shorter than its place.
        unsafe {
            SetupDiSetDeviceRegistryPropertyW(self.set, &mut self.device, SPDRP_CLASSGUID, Some(&class))?;
            SetupDiGetDeviceInstallParamsW(self.set, Some(&self.device), &mut options)?;
            options.Flags |= DI_ENUMSINGLEINF;
            options.FlagsEx |= DI_FLAGSEX_ALLOWEXCLUDEDDRVS;
            options.DriverPath = [0; 260];
            options.DriverPath.iter_mut().zip(file).for_each(|(to, from)| *to = from);
            SetupDiSetDeviceInstallParamsW(self.set, Some(&self.device), &options)?;
            SetupDiBuildDriverInfoList(self.set, Some(&mut self.device), SPDIT_CLASSDRIVER)?;
            SetupDiEnumDriverInfoW(self.set, Some(&self.device), SPDIT_CLASSDRIVER, 0, &mut driver)?;
        }
        Ok(driver)
    }
}

impl Drop for Installing {
    fn drop(&mut self) {
        // SAFETY: the list was made by this value.
        let _ = unsafe { SetupDiDestroyDeviceInfoList(self.set) };
    }
}

/// Windows chooses for a device again, which makes a keyboard of a remote.
fn give_back(id: &HSTRING) -> Result<()> {
    Installing::open(id)?.install(None)
}

fn take(id: &HSTRING) -> Result<()> {
    let mut device = Installing::open(id)?;
    let done = device.passing().and_then(|driver| device.install(Some(&driver)));
    if done.is_err() {
        // Its class has been changed already.
        let _ = give_back(id);
    }
    done
}

/// The part that runs as administrator: `take` or `give-back`, and the
/// addresses of the remotes. Without any, all of them are given back.
pub fn change(arguments: &[String]) -> u32 {
    let Some((word, addresses)) = arguments.split_first() else { return 2 };
    let known = |address: &String| address.len() == 12 && address.bytes().all(|b| b.is_ascii_hexdigit());
    let own = word == TAKE;
    if (!own && word != GIVE_BACK) || (own && addresses.is_empty()) || !addresses.iter().all(known) {
        return 2;
    }
    let mut found: Vec<Part> = addresses.iter().flat_map(|address| parts(Some(address))).collect();
    if addresses.is_empty() {
        found = parts(None);
    }
    found.retain(|part| part.ours != own);
    if found.is_empty() {
        return NOTHING;
    }
    let mut good = true;
    for part in found {
        if let Err(e) = if own { take(&part.id) } else { give_back(&part.id) } {
            eprintln!("{}: {e}", part.id);
            good = false;
        }
    }
    if good { 0 } else { 1 }
}

/// Start this program as administrator and wait until it has done its work.
fn elevated(arguments: &str) -> Result<u32> {
    let program = crate::paths::program().ok_or_else(Error::empty)?;
    let (program, arguments) = (HSTRING::from(program.as_os_str()), HSTRING::from(arguments));
    let mut order = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        // Without the window in front, which may be that of a browser, the
        // question of Windows only blinks in the taskbar.
        // SAFETY: only asks for it.
        hwnd: unsafe { GetForegroundWindow() },
        lpVerb: w!("runas"),
        lpFile: PCWSTR(program.as_ptr()),
        lpParameters: PCWSTR(arguments.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: the texts outlive the call, and the process is closed once.
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let started = ShellExecuteExW(&mut order);
        if com.is_ok() {
            CoUninitialize();
        }
        started?;
        let mut code = 1;
        if WaitForSingleObject(order.hProcess, LONGEST.as_millis() as u32) == WAIT_OBJECT_0 {
            let _ = GetExitCodeProcess(order.hProcess, &mut code);
        }
        let _ = CloseHandle(order.hProcess);
        Ok(code)
    }
}

/// Ask the user, with the dialog of Windows, and change who gets the keys.
pub async fn request(remotes: &[String], own: bool) -> Res<()> {
    let addresses: Vec<String> = remotes.iter().filter_map(|a| super::number(a)).map(super::plain).collect();
    if addresses.is_empty() {
        return input("请先添加蓝牙遥控器。");
    }
    let order = format!("remote-driver {} {}", if own { TAKE } else { GIVE_BACK }, addresses.join(" "));
    match tokio::task::spawn_blocking(move || elevated(&order)).await {
        Ok(Ok(0)) => Ok(()),
        // It is as it should be, or Windows does not know the remote.
        Ok(Ok(NOTHING)) if !own || addresses.iter().any(|address| is_ours(address) == Some(true)) => Ok(()),
        Ok(Ok(NOTHING)) => service("没有找到遥控器。请确认它已与这台电脑配对，按任意键唤醒后重试。"),
        Ok(Err(e)) if e.code() == ERROR_CANCELLED.to_hresult() => Err(Fail::Input("没有授权，设置未改变。".into())),
        other => {
            debug!("remote driver: {other:?}");
            service("更换遥控器的驱动没有成功，请重试。")
        }
    }
}

/// Before this program is removed: remotes become keyboards again. Asks only
/// if there is one to give back.
pub fn give_all_back() -> u32 {
    if parts(None).iter().any(|part| part.ours) {
        return elevated(&format!("remote-driver {GIVE_BACK}")).unwrap_or(1);
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_remotes_are_ever_changed() {
        let ask = |words: &[&str]| change(&words.iter().map(|w| w.to_string()).collect::<Vec<_>>());
        assert_eq!((ask(&[]), ask(&["take"]), ask(&["take", "HID_DEVICE"])), (2, 2, 2));
        assert_eq!((ask(&["other", "a0b1c2d3e4f5"]), ask(&["take", "a0b1c2d3e4f5 x"])), (2, 2));
        // Nobody has this address.
        assert_eq!((ask(&["take", "ffffffffffff"]), ask(&["give-back", "ffffffffffff"])), (NOTHING, NOTHING));
        assert_eq!((is_ours("ffffffffffff"), places("ffffffffffff").len()), (None, 0));
    }

    #[test]
    fn lists_of_windows_are_taken_apart() {
        let list: Vec<u16> = "one\0two\0\0".encode_utf16().collect();
        assert_eq!(texts(&list).collect::<Vec<_>>(), ["one", "two"]);
        assert_eq!(texts(&[0]).count(), 0);
        // Whatever this computer has: every part with keys belongs to somebody.
        assert!(parts(None).iter().all(|part| !part.id.is_empty()));
    }

    #[test]
    fn the_driver_that_does_nothing_comes_with_windows() {
        let folder = std::env::var("SystemRoot").unwrap();
        let file = std::fs::read(std::path::Path::new(&folder).join("INF").join(PASSING_FILE)).unwrap();
        let text = String::from_utf8_lossy(&file).replace('\0', "").to_lowercase();
        assert!(text.contains(&PASSING_CLASS.to_lowercase()) && text.contains("genericumpass"));
    }
}
