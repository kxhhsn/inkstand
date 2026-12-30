//! Keys read from the remote itself. Windows lets a program do that once the
//! remote is no keyboard for it any more, see `driver.rs`.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use log::debug;
use tokio::sync::mpsc;
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::HumanInterfaceDevice::*;
use windows::Win32::Foundation::{CloseHandle, ERROR_IO_PENDING, GENERIC_READ, HANDLE, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, ReadFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED};
use windows::Win32::System::Threading::CreateEventW;
use windows::core::{HRESULT, HSTRING, Result};

use super::super::Signal;
use super::super::usages::Held;
use super::driver;

/// How often to look whether somebody still wants the keys.
const LOOK: Duration = Duration::from_millis(250);

/// What a remote is told by, shared with the function that Windows calls when
/// the device is to be removed or gets another driver.
#[derive(Default)]
struct Leaving {
    asked: AtomicBool,
    closed: AtomicBool,
}

/// Windows waits for this before it takes the device away. If somebody still
/// had it open, it would want a restart of the computer instead.
unsafe extern "system" fn changed(
    _: HCMNOTIFICATION, leaving: *const c_void, action: CM_NOTIFY_ACTION, _: *const CM_NOTIFY_EVENT_DATA, _: u32,
) -> u32 {
    if action == CM_NOTIFY_ACTION_DEVICEQUERYREMOVE {
        // SAFETY: the pointer belongs to a device that ends this
        // notification before it goes.
        let leaving = unsafe { &*leaving.cast::<Leaving>() };
        leaving.asked.store(true, Ordering::Release);
        let begun = Instant::now();
        while !leaving.closed.load(Ordering::Acquire) && begun.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    0
}

struct Device {
    file: HANDLE,
    event: HANDLE,
    data: PHIDP_PREPARSED_DATA,
    /// Bytes of the longest report, and the most keys in one.
    length: usize,
    most: u32,
    leaving: Box<Leaving>,
    notification: HCMNOTIFICATION,
}

impl Device {
    fn open(place: &HSTRING) -> Result<Self> {
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        // SAFETY: everything that is opened here belongs to the value, which
        // closes it again.
        unsafe {
            let file = CreateFileW(place, GENERIC_READ.0, share, None, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, None)?;
            let mut device = Self {
                file,
                event: HANDLE::default(),
                data: PHIDP_PREPARSED_DATA::default(),
                length: 0,
                most: 0,
                leaving: Box::default(),
                notification: HCMNOTIFICATION::default(),
            };
            device.event = CreateEventW(None, true, false, None)?;
            let mut about = HIDP_CAPS::default();
            if !HidD_GetPreparsedData(file, &mut device.data)
                || HidP_GetCaps(device.data, &mut about) != HIDP_STATUS_SUCCESS
            {
                return Err(windows::core::Error::from_thread());
            }
            device.length = about.InputReportByteLength as usize;
            device.most = HidP_MaxUsageListLength(HidP_Input, None, device.data);
            let mut filter = CM_NOTIFY_FILTER {
                cbSize: size_of::<CM_NOTIFY_FILTER>() as u32,
                FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEHANDLE,
                ..Default::default()
            };
            filter.u.DeviceHandle.hTarget = file;
            let leaving = std::ptr::from_ref(&*device.leaving).cast();
            CM_Register_Notification(&filter, Some(leaving), Some(changed), &mut device.notification);
            Ok(device)
        }
    }

    /// The keys that are down, each with its page, as a report names them.
    fn usages(&self, report: &[u8]) -> Vec<(u16, u16)> {
        let mut count = self.most;
        let mut list = vec![USAGE_AND_PAGE::default(); count as usize];
        // SAFETY: the list has room for as many as are announced.
        let read = unsafe { HidP_GetUsagesEx(HidP_Input, None, list.as_mut_ptr(), &mut count, self.data, report) };
        list.truncate(if read == HIDP_STATUS_SUCCESS { count as usize } else { 0 });
        list.into_iter().map(|key| (key.UsagePage, key.Usage)).collect()
    }

    /// Hand out keys until nobody wants them, or the remote is gone.
    fn read(&self, signals: &mpsc::Sender<Signal>, ended: &dyn Fn() -> bool) {
        let mut held = Held::default();
        let tell = |(name, value): (&str, i32)| signals.blocking_send(Signal::Key(name.to_string(), value)).is_ok();
        let mut report = vec![0u8; self.length];
        'reports: loop {
            let mut pending = OVERLAPPED { hEvent: self.event, ..Default::default() };
            // SAFETY: the buffer and the structure stay where they are until
            // the request is complete or cancelled, which is waited for.
            let asked = unsafe { ReadFile(self.file, Some(&mut report), None, Some(&mut pending)) };
            if asked.is_err_and(|e| e.code() != ERROR_IO_PENDING.to_hresult()) {
                break;
            }
            let count = loop {
                let patience =
                    held.deadline().map_or(LOOK, |at| at.saturating_duration_since(Instant::now()).min(LOOK));
                let (mut count, patience) = (0, patience.as_millis().max(1) as u32);
                // SAFETY: as above.
                match unsafe { GetOverlappedResultEx(self.file, &pending, &mut count, patience, false) } {
                    Ok(()) => break count as usize,
                    Err(e) if e.code() == HRESULT::from_win32(WAIT_TIMEOUT.0) => {}
                    Err(_) => break 'reports,
                }
                let wanted = held.tick(Instant::now()).is_none_or(tell);
                if !wanted || ended() || self.leaving.asked.load(Ordering::Acquire) {
                    // SAFETY: as above.
                    unsafe {
                        let _ = CancelIoEx(self.file, Some(&pending));
                        let _ = GetOverlappedResult(self.file, &pending, &mut count, true);
                    }
                    break 'reports;
                }
            };
            let Some(number) = report.first().filter(|_| count > 0) else { continue };
            let usages = self.usages(&report[..count]);
            if !held.report(*number, usages.into_iter(), Instant::now()).into_iter().all(tell) {
                break;
            }
        }
        for event in held.release() {
            tell(event);
        }
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: all of it was opened by this value. The file goes first,
        // because the notification ends only after nobody waits for that.
        unsafe {
            let _ = CloseHandle(self.file);
            self.leaving.closed.store(true, Ordering::Release);
            if !self.notification.is_invalid() {
                CM_Unregister_Notification(self.notification);
            }
            if self.data.0 != 0 {
                HidD_FreePreparsedData(self.data);
            }
            let _ = CloseHandle(self.event);
        }
    }
}

// SAFETY: the handles may be used by any thread, and only one does.
unsafe impl Send for Device {}

/// Read the remote until it is gone, gets another driver or `stop` is set.
pub fn read(address: &str, signals: &mpsc::Sender<Signal>, stop: &AtomicBool) {
    let over = AtomicBool::new(false);
    std::thread::scope(|threads| {
        for place in driver::places(address) {
            match Device::open(&place) {
                Ok(device) => {
                    let over = &over;
                    threads.spawn(move || {
                        device.read(signals, &|| stop.load(Ordering::Relaxed) || over.load(Ordering::Relaxed));
                        // The parts of a remote come and go together.
                        over.store(true, Ordering::Relaxed);
                    });
                }
                Err(e) => debug!("remote keys: {e}"),
            }
        }
    });
}
