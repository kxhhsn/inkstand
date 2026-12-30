//! Keys of a remote, read from the input device that macOS makes of it.
//!
//! An ordinary program may read such a device, but not keep it to itself. So
//! the system is told to make nothing of the keys of this one remote, and they
//! neither reach the window in front nor change the volume of the Mac. That
//! setting is gone when the remote connects anew, and undone at the end.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use core_foundation::array::{CFArray, CFArrayRef};
use core_foundation::base::{Boolean, CFAllocatorRef, CFType, CFTypeRef, TCFType, kCFAllocatorDefault};
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::runloop::{CFRunLoop, CFRunLoopRunResult, kCFRunLoopDefaultMode};
use core_foundation::string::{CFString, CFStringRef};
use io_kit_sys::hid::base::{IOHIDDeviceRef, IOHIDValueRef};
use io_kit_sys::hid::device::*;
use io_kit_sys::hid::element::{IOHIDElementGetUsage, IOHIDElementGetUsagePage};
use io_kit_sys::hid::manager::*;
use io_kit_sys::hid::value::{IOHIDValueGetElement, IOHIDValueGetIntegerValue, IOHIDValueGetLength};
use io_kit_sys::ret::{IOReturn, kIOReturnExclusiveAccess, kIOReturnSuccess};
use log::{debug, warn};
use parking_lot::Mutex;
use tokio::sync::mpsc;

use super::super::session::LOOK;
use super::super::usages::{self, Held};
use super::super::{KeyState, Signal};
use super::access;

/// The input device is there a moment before the part that makes keystrokes.
const SERVICE: Duration = Duration::from_secs(3);
/// A key that does nothing.
const NOTHING: i64 = 0x7_0000_0000;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOHIDEventSystemClientCreateSimpleClient(allocator: CFAllocatorRef) -> CFTypeRef;
    fn IOHIDEventSystemClientCopyServices(client: CFTypeRef) -> CFArrayRef;
    fn IOHIDServiceClientCopyProperty(service: CFTypeRef, key: CFStringRef) -> CFTypeRef;
    fn IOHIDServiceClientSetProperty(service: CFTypeRef, key: CFStringRef, property: CFTypeRef) -> Boolean;
}

/// What macOS tells about an input device without opening it.
#[derive(Clone, Debug, PartialEq)]
pub struct About {
    pub identity: String,
    pub name: String,
    pub vendor: i64,
    pub product: i64,
    location: i64,
    pub wireless: bool,
}

fn property(device: IOHIDDeviceRef, name: &str) -> Option<CFType> {
    // SAFETY: the device is one that macOS has just handed out or that is
    // kept, and the answer belongs to it.
    unsafe {
        let found = IOHIDDeviceGetProperty(device, CFString::new(name).as_concrete_TypeRef());
        (!found.is_null()).then(|| CFType::wrap_under_get_rule(found))
    }
}

/// `None` for devices that are not connected by themselves.
fn about(device: IOHIDDeviceRef) -> Option<About> {
    let text = |name| property(device, name)?.downcast::<CFString>().map(|text| text.to_string());
    let number = |name| property(device, name)?.downcast::<CFNumber>()?.to_i64();
    Some(About {
        identity: text("PhysicalDeviceUniqueID")?.to_ascii_uppercase(),
        name: text("Product").unwrap_or_default(),
        vendor: number("VendorID").unwrap_or(0),
        product: number("ProductID").unwrap_or(0),
        location: number("LocationID").unwrap_or(0),
        wireless: text("Transport").is_some_and(|how| how.starts_with("Bluetooth")),
    })
}

/// Let macOS report to this thread for a while.
fn wait(most: Duration) {
    // SAFETY: only reads the name of the mode.
    let mode = unsafe { kCFRunLoopDefaultMode };
    if CFRunLoop::run_in_mode(mode, most, true) == CFRunLoopRunResult::Finished {
        // There is nothing that could report.
        std::thread::sleep(most);
    }
}

/// A device, kept from being freed.
type Kept = (IOHIDDeviceRef, CFType);

struct Known {
    identity: Option<String>,
    devices: RefCell<Vec<Kept>>,
}

/// The input devices with one identity, or all, as they come and go. Works
/// while the thread that has made this waits, see [`wait`].
struct Watch {
    manager: IOHIDManagerRef,
    known: Box<Known>,
}

unsafe extern "C" fn came(context: *mut c_void, _: IOReturn, _: *mut c_void, device: IOHIDDeviceRef) {
    // SAFETY: the context belongs to a watch, which ends the reports before it
    // goes.
    let known = unsafe { &*context.cast::<Known>() };
    if about(device).is_some_and(|found| known.identity.as_ref().is_none_or(|wanted| *wanted == found.identity)) {
        // SAFETY: a device that macOS hands out.
        let kept = unsafe { CFType::wrap_under_get_rule(device.cast()) };
        known.devices.borrow_mut().push((device, kept));
    }
}

unsafe extern "C" fn went(context: *mut c_void, _: IOReturn, _: *mut c_void, device: IOHIDDeviceRef) {
    // SAFETY: as above.
    let known = unsafe { &*context.cast::<Known>() };
    known.devices.borrow_mut().retain(|(kept, _)| *kept != device);
}

impl Watch {
    fn new(identity: Option<&str>) -> Self {
        let known = Box::new(Known { identity: identity.map(str::to_ascii_uppercase), devices: RefCell::default() });
        let context = std::ptr::from_ref(&*known).cast_mut().cast();
        // SAFETY: the manager is only used by this thread, and the context
        // outlives it.
        let manager = unsafe {
            let manager = IOHIDManagerCreate(kCFAllocatorDefault, kIOHIDManagerOptionNone);
            IOHIDManagerSetDeviceMatching(manager, std::ptr::null());
            IOHIDManagerRegisterDeviceMatchingCallback(manager, came, context);
            IOHIDManagerRegisterDeviceRemovalCallback(manager, went, context);
            let here = CFRunLoop::get_current();
            IOHIDManagerScheduleWithRunLoop(manager, here.as_concrete_TypeRef(), kCFRunLoopDefaultMode);
            manager
        };
        Self { manager, known }
    }

    fn devices(&self) -> Vec<Kept> {
        self.known.devices.borrow().clone()
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: made by this thread, and released once.
        unsafe {
            let here = CFRunLoop::get_current();
            IOHIDManagerUnscheduleFromRunLoop(self.manager, here.as_concrete_TypeRef(), kCFRunLoopDefaultMode);
            drop(CFType::wrap_under_create_rule(self.manager.cast_const().cast()));
        }
    }
}

/// All input devices that are connected by themselves.
pub fn present() -> Vec<About> {
    let watch = Watch::new(None);
    let begun = Instant::now();
    // They are reported one after the other.
    while begun.elapsed() < Duration::from_millis(150) {
        wait(Duration::from_millis(50));
    }
    watch.devices().iter().filter_map(|(device, _)| about(*device)).collect()
}

/// Remotes the system makes nothing of right now, by maker, model and place.
/// One that is about to be served anew is in the list twice.
static SILENT: Mutex<Vec<(i64, i64, i64)>> = Mutex::new(Vec::new());

/// Tell the system to make nothing of the keys of a remote, or to go on as
/// before. True if it does so from now on.
fn silence(remote: (i64, i64, i64), on: bool) -> bool {
    let pair = |usage: (u16, u16)| {
        let source = (usage.0 as i64) << 32 | usage.1 as i64;
        let entry = |name: &str, value: i64| (CFString::new(name), CFNumber::from(value));
        CFDictionary::from_CFType_pairs(&[
            entry("HIDKeyboardModifierMappingSrc", source),
            entry("HIDKeyboardModifierMappingDst", NOTHING),
        ])
    };
    let map: Vec<_> = if on { usages::all().map(pair).collect() } else { Vec::new() };
    let map = CFArray::from_CFTypes(&map);
    let key = CFString::new("UserKeyMapping");
    let mut done = false;
    // SAFETY: what is copied or created here is released by its wrapper, and
    // the services live as long as the list they are in.
    unsafe {
        let client = IOHIDEventSystemClientCreateSimpleClient(kCFAllocatorDefault);
        if client.is_null() {
            return false;
        }
        let client = CFType::wrap_under_create_rule(client);
        let services = IOHIDEventSystemClientCopyServices(client.as_CFTypeRef());
        if services.is_null() {
            return false;
        }
        for service in CFArray::<CFType>::wrap_under_create_rule(services).iter() {
            let service = service.as_CFTypeRef();
            let copy = |name: &CFString| {
                let found = IOHIDServiceClientCopyProperty(service, name.as_concrete_TypeRef());
                (!found.is_null()).then(|| CFType::wrap_under_create_rule(found))
            };
            let number = |name| copy(&CFString::new(name))?.downcast::<CFNumber>()?.to_i64();
            if (number("VendorID"), number("ProductID"), number("LocationID"))
                != (Some(remote.0), Some(remote.1), Some(remote.2))
            {
                continue;
            }
            let set = IOHIDServiceClientSetProperty(service, key.as_concrete_TypeRef(), map.as_CFTypeRef()) != 0;
            let now = copy(&key).and_then(|list| list.downcast::<CFArray>()).map_or(0, |list| list.len());
            done = set && now == map.len();
        }
    }
    done
}

/// Before the program ends: remotes are keyboards for the system again.
pub fn give_all_back() {
    for remote in std::mem::take(&mut *SILENT.lock()) {
        silence(remote, false);
    }
}

/// What a remote has reported and nobody has looked at yet.
#[derive(Default)]
struct Heard {
    keys: RefCell<Vec<((u16, u16), bool)>>,
    gone: Cell<bool>,
}

unsafe extern "C" fn changed(context: *mut c_void, _: IOReturn, _: *mut c_void, value: IOHIDValueRef) {
    // SAFETY: the context belongs to a device that ends the reports before it
    // goes, and macOS hands out the value for the time of this call.
    let (heard, usage, length, number) = unsafe {
        let element = IOHIDValueGetElement(value);
        let usage = (IOHIDElementGetUsagePage(element) as u16, IOHIDElementGetUsage(element) as u16);
        let length = IOHIDValueGetLength(value);
        // Longer ones are no numbers, and macOS would read beyond their end.
        let number = if length <= 8 { IOHIDValueGetIntegerValue(value) } else { 0 };
        (&*context.cast::<Heard>(), usage, length, number)
    };
    if length <= 8 {
        heard.keys.borrow_mut().push((usage, number != 0));
    }
}

unsafe extern "C" fn removed(context: *mut c_void, _: IOReturn, _: *mut c_void) {
    // SAFETY: as above.
    unsafe { &*context.cast::<Heard>() }.gone.set(true);
}

/// The open input devices of a remote. Most have one.
struct Open {
    devices: Vec<Kept>,
    heard: Box<Heard>,
}

impl Open {
    fn new(devices: Vec<Kept>) -> Result<Self, IOReturn> {
        let mut open = Self { devices: Vec::new(), heard: Box::default() };
        let context = std::ptr::from_ref(&*open.heard).cast_mut().cast();
        for (device, kept) in devices {
            // SAFETY: the device is kept, and closed again by this value.
            unsafe {
                let result = IOHIDDeviceOpen(device, 0);
                if result != kIOReturnSuccess {
                    return Err(result);
                }
                open.devices.push((device, kept));
                IOHIDDeviceRegisterInputValueCallback(device, changed, context);
                IOHIDDeviceRegisterRemovalCallback(device, removed, context);
                let here = CFRunLoop::get_current();
                IOHIDDeviceScheduleWithRunLoop(device, here.as_concrete_TypeRef(), kCFRunLoopDefaultMode);
            }
        }
        Ok(open)
    }

    /// Hand out keys until the remote is gone or nobody wants them any more.
    fn read(&self, signals: &mpsc::Sender<Signal>, over: &dyn Fn() -> bool) {
        let mut held = Held::default();
        let mut down: Vec<(u16, u16)> = Vec::new();
        let tell = |(name, value): (&str, i32)| signals.blocking_send(Signal::Key(name.to_string(), value)).is_ok();
        while !over() && !self.heard.gone.get() {
            wait(held.deadline().map_or(LOOK, |at| at.saturating_duration_since(Instant::now()).min(LOOK)));
            let now = Instant::now();
            for (usage, is_down) in self.heard.keys.take() {
                down.retain(|known| *known != usage);
                if is_down {
                    down.push(usage);
                }
                if !held.report(0, down.iter().copied(), now).into_iter().all(tell) {
                    return;
                }
            }
            if !held.tick(now).is_none_or(tell) {
                return;
            }
        }
        for event in held.release() {
            tell(event);
        }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        for (device, _) in &self.devices {
            // SAFETY: opened by this value on this thread.
            unsafe {
                let here = CFRunLoop::get_current();
                IOHIDDeviceUnscheduleFromRunLoop(*device, here.as_concrete_TypeRef(), kCFRunLoopDefaultMode);
                IOHIDDeviceClose(*device, 0);
            }
        }
    }
}

/// Hand out the keys of a remote until somebody sets `stop`.
pub fn serve(identity: &str, signals: &mpsc::Sender<Signal>, stop: &AtomicBool) {
    let over = || stop.load(Ordering::Relaxed) || signals.is_closed();
    let mut told = None;
    let mut tell = |state: KeyState| {
        if told.replace(state) != Some(state) {
            let _ = signals.blocking_send(Signal::Keys(state));
        }
    };
    let watch = Watch::new(Some(identity));
    wait(Duration::from_millis(100));
    while !over() {
        let devices = watch.devices();
        let Some(remote) = devices.first().and_then(|(device, _)| about(*device)) else {
            tell(KeyState::Missing);
            wait(LOOK);
            continue;
        };
        if !access::may_read_keys() {
            tell(KeyState::Denied);
            wait(Duration::from_secs(1));
            continue;
        }
        let place = (remote.vendor, remote.product, remote.location);
        // First of all, so that a thread that just ends leaves it as it is.
        SILENT.lock().push(place);
        let begun = Instant::now();
        let mut silent = silence(place, true);
        while !silent && !over() && begun.elapsed() < SERVICE {
            wait(Duration::from_millis(100));
            silent = silence(place, true);
        }
        if !silent {
            warn!("系统没有接受设置，遥控器的按键可能同时作用于当前窗口。");
        }
        match Open::new(devices) {
            Ok(open) => {
                tell(KeyState::Taken);
                open.read(signals, &over);
            }
            Err(e) => {
                debug!("remote keys: {e:#x}");
                tell(if e == kIOReturnExclusiveAccess { KeyState::Busy } else { KeyState::Denied });
                wait(Duration::from_secs(2));
            }
        }
        let mut all = SILENT.lock();
        if let Some(mine) = all.iter().position(|known| *known == place) {
            all.swap_remove(mine);
        }
        if !all.contains(&place) {
            silence(place, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_devices_are_listed_without_any_permission() {
        // A computer for tests may have none, but asking does no harm.
        for device in present() {
            assert!(!device.identity.is_empty() && device.identity == device.identity.to_uppercase());
        }
    }

    #[test]
    fn only_the_chosen_remote_is_silenced() {
        // Nothing has this maker and model, so nothing may be changed.
        assert!(!silence((0xffff, 0xffff, -1), true) && !silence((0xffff, 0xffff, -1), false));
        give_all_back();
    }

    #[tokio::test]
    async fn a_remote_that_is_not_there_is_missing() {
        let (signals, mut told) = mpsc::channel(8);
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let ended = stop.clone();
        let thread = std::thread::spawn(move || serve("01234567-89AB-CDEF-0123-456789ABCDEF", &signals, &ended));
        assert_eq!(told.recv().await, Some(Signal::Keys(KeyState::Missing)));
        stop.store(true, Ordering::Relaxed);
        tokio::task::spawn_blocking(move || thread.join().unwrap()).await.unwrap();
        assert_eq!(told.recv().await, None);
    }
}
