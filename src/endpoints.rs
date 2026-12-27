// Windows Core Audio notifications. Callback only posts a message, never calls the audio engine.
use crate::remote::wide;
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    sync::atomic::{AtomicU32, Ordering},
};
use windows_sys::{
    core::GUID,
    Win32::{
        Foundation::HWND,
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
            COINIT_APARTMENTTHREADED,
        },
        UI::WindowsAndMessaging::PostMessageW,
    },
};
pub const DEVICE_EVENT: u32 = 0x8001;
const CLSID: GUID = GUID {
    data1: 0xbcde0395,
    data2: 0xe52f,
    data3: 0x467c,
    data4: [0x8e, 0x3d, 0xc4, 0x57, 0x92, 0x91, 0x69, 0x2e],
};
const ENUM_IID: GUID = GUID {
    data1: 0xa95664d2,
    data2: 0x9614,
    data3: 0x4f35,
    data4: [0xa7, 0x46, 0xde, 0x8d, 0xb6, 0x36, 0x17, 0xe6],
};
const NOTIFY_IID: GUID = GUID {
    data1: 0x7991eec9,
    data2: 0x7e89,
    data3: 0x4d85,
    data4: [0x83, 0x90, 0x6c, 0x70, 0x3c, 0xec, 0x60, 0xc0],
};
const UNKNOWN_IID: GUID = GUID {
    data1: 0,
    data2: 0,
    data3: 0,
    data4: [0xc0, 0, 0, 0, 0, 0, 0, 0x46],
};
fn eq(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}
#[repr(C)]
struct PropertyKey {
    fmtid: GUID,
    pid: u32,
}
#[repr(C)]
struct Callback {
    table: *const VTable,
    refs: AtomicU32,
    window: HWND,
}
#[repr(C)]
struct VTable {
    query: unsafe extern "system" fn(*mut Callback, *const GUID, *mut *mut c_void) -> i32,
    add: unsafe extern "system" fn(*mut Callback) -> u32,
    release: unsafe extern "system" fn(*mut Callback) -> u32,
    state: unsafe extern "system" fn(*mut Callback, *const u16, u32) -> i32,
    added: unsafe extern "system" fn(*mut Callback, *const u16) -> i32,
    removed: unsafe extern "system" fn(*mut Callback, *const u16) -> i32,
    default_change: unsafe extern "system" fn(*mut Callback, i32, i32, *const u16) -> i32,
    property: unsafe extern "system" fn(*mut Callback, *const u16, PropertyKey) -> i32,
}
unsafe extern "system" fn query(
    this: *mut Callback,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> i32 {
    if out.is_null() || iid.is_null() {
        return 0x80004003u32 as i32;
    }
    *out = null_mut();
    if eq(&*iid, &UNKNOWN_IID) || eq(&*iid, &NOTIFY_IID) {
        *out = this.cast();
        add(this);
        0
    } else {
        0x80004002u32 as i32
    }
}
unsafe extern "system" fn add(this: *mut Callback) -> u32 {
    (*this).refs.fetch_add(1, Ordering::Relaxed) + 1
}
unsafe extern "system" fn release(this: *mut Callback) -> u32 {
    let n = (*this).refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if n == 0 {
        drop(Box::from_raw(this));
    }
    n
}
unsafe extern "system" fn state(this: *mut Callback, _: *const u16, _: u32) -> i32 {
    notify(this)
}
unsafe extern "system" fn added(this: *mut Callback, _: *const u16) -> i32 {
    notify(this)
}
unsafe extern "system" fn default_change(
    this: *mut Callback,
    _: i32,
    _: i32,
    _: *const u16,
) -> i32 {
    notify(this)
}
unsafe extern "system" fn property(this: *mut Callback, _: *const u16, _: PropertyKey) -> i32 {
    notify(this)
}
unsafe fn notify(this: *mut Callback) -> i32 {
    PostMessageW((*this).window, DEVICE_EVENT, 0, 0);
    0
}
static TABLE: VTable = VTable {
    query,
    add,
    release,
    state,
    added,
    removed: added,
    default_change,
    property,
};
unsafe fn method(object: *mut c_void, index: usize) -> *const c_void {
    *(*(object as *mut *mut *const c_void)).add(index)
}
unsafe fn release_com(object: *mut c_void) {
    let f: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(method(object, 2));
    f(object);
}
pub struct Endpoints {
    enumerator: *mut c_void,
    callback: *mut Callback,
    initialized: bool,
    pub subscribed: bool,
}
impl Endpoints {
    pub fn new(window: HWND) -> Option<Self> {
        unsafe {
            if CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) < 0 {
                return None;
            }
            let mut enumerator = null_mut();
            if CoCreateInstance(
                &CLSID,
                null_mut(),
                CLSCTX_INPROC_SERVER,
                &ENUM_IID,
                &mut enumerator,
            ) < 0
                || enumerator.is_null()
            {
                CoUninitialize();
                return None;
            }
            let callback = Box::into_raw(Box::new(Callback {
                table: &TABLE,
                refs: AtomicU32::new(1),
                window,
            }));
            let register: unsafe extern "system" fn(*mut c_void, *mut Callback) -> i32 =
                std::mem::transmute(method(enumerator, 6));
            let subscribed = register(enumerator, callback) >= 0;
            Some(Self {
                enumerator,
                callback,
                initialized: true,
                subscribed,
            })
        }
    }
    /// None means the SDK gave a non-MMDevice identifier; caller can use SDK enumeration.
    pub fn active(&self, id: &str) -> Option<bool> {
        unsafe {
            let pos = id.find("{0.0.0.")?;
            let normalized = &id[pos..];
            let get: unsafe extern "system" fn(*mut c_void, *const u16, *mut *mut c_void) -> i32 =
                std::mem::transmute(method(self.enumerator, 5));
            let mut device = null_mut();
            if get(self.enumerator, wide(normalized).as_ptr(), &mut device) < 0 || device.is_null()
            {
                return Some(false);
            }
            let get_state: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32 =
                std::mem::transmute(method(device, 6));
            let mut state = 0;
            let rc = get_state(device, &mut state);
            release_com(device);
            if rc < 0 {
                None
            } else {
                Some(state == 1)
            }
        }
    }
}
impl Drop for Endpoints {
    fn drop(&mut self) {
        unsafe {
            if self.subscribed {
                let unregister: unsafe extern "system" fn(*mut c_void, *mut Callback) -> i32 =
                    std::mem::transmute(method(self.enumerator, 7));
                unregister(self.enumerator, self.callback);
            }
            release_com(self.enumerator);
            release(self.callback);
            if self.initialized {
                CoUninitialize();
            }
        }
    }
}
