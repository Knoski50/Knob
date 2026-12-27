use crate::model::Device;
use std::{
    ffi::{CString, OsStr},
    mem::transmute,
    os::windows::ffi::OsStrExt,
    path::PathBuf,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, FreeLibrary, HMODULE, INVALID_HANDLE_VALUE},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        },
        LibraryLoader::{
            GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
        },
        Registry::{
            RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6432KEY,
            RRF_SUBKEY_WOW6464KEY,
        },
        RemoteDesktop::ProcessIdToSessionId,
        Threading::GetCurrentProcessId,
    },
};

pub fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(Some(0)).collect()
}
fn from_wide(data: &[u16]) -> String {
    String::from_utf16_lossy(&data[..data.iter().position(|x| *x == 0).unwrap_or(data.len())])
}
type NoArg = unsafe extern "system" fn() -> i32;
type Run = unsafe extern "system" fn(i32) -> i32;
type Type = unsafe extern "system" fn(*mut i32) -> i32;
type GetFloat = unsafe extern "system" fn(*const i8, *mut f32) -> i32;
type SetFloat = unsafe extern "system" fn(*const i8, f32) -> i32;
type GetString = unsafe extern "system" fn(*const i8, *mut u16) -> i32;
type SetString = unsafe extern "system" fn(*const i8, *const u16) -> i32;
type Desc = unsafe extern "system" fn(i32, *mut i32, *mut u16, *mut u16) -> i32;
pub enum Connection {
    Banana,
    Starting,
    Absent,
    OtherEdition,
    Unavailable,
}

pub struct Remote {
    module: HMODULE,
    login: NoArg,
    logout: NoArg,
    run: Run,
    vm_type: Type,
    dirty: NoArg,
    get_float: GetFloat,
    set_float: SetFloat,
    get_string: GetString,
    set_string: SetString,
    count: NoArg,
    desc: Desc,
    logged_in: bool,
}
fn candidates() -> Vec<PathBuf> {
    let mut paths = vec![];
    let dll = if cfg!(target_pointer_width = "64") {
        "VoicemeeterRemote64.dll"
    } else {
        "VoicemeeterRemote.dll"
    };
    for key in [
        "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\VB:Voicemeeter {17359A74-1236-5467}",
        "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\VB:Voicemeeter",
    ] {
        for view in [RRF_SUBKEY_WOW6464KEY,RRF_SUBKEY_WOW6432KEY] {
            let mut buf=[0u16;2048]; let mut bytes=(buf.len()*2) as u32;
            let rc=unsafe { RegGetValueW(HKEY_LOCAL_MACHINE,wide(key).as_ptr(),wide("UninstallString").as_ptr(),
                RRF_RT_REG_SZ|view,std::ptr::null_mut(),buf.as_mut_ptr().cast(),&mut bytes) };
            if rc==0 {
                let cmd=from_wide(&buf);
                let exe=if let Some(quoted)=cmd.trim_start().strip_prefix('"') { quoted.split('"').next().unwrap_or("") }
                    else { let end=cmd.to_ascii_lowercase().find(".exe").map(|i|i+4).unwrap_or(cmd.len()); &cmd[..end] };
                if let Some(parent)=PathBuf::from(exe).parent().filter(|p| p.is_absolute()) { paths.push(parent.join(dll)); }
            }
        }
    }
    for env in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(root) = std::env::var_os(env) {
            paths.push(PathBuf::from(root).join("VB").join("Voicemeeter").join(dll));
        }
    }
    paths
}
impl Remote {
    pub fn load() -> Result<Self, String> {
        unsafe {
            for path in candidates() {
                if !path.is_file() {
                    continue;
                }
                let module = LoadLibraryExW(
                    wide(&path).as_ptr(),
                    std::ptr::null_mut(),
                    LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
                );
                if module.is_null() {
                    continue;
                }
                macro_rules! symbol {
                    ($name:literal,$ty:ty) => {{
                        match GetProcAddress(module, concat!($name, "\0").as_ptr()) {
                            Some(f) => transmute::<unsafe extern "system" fn() -> isize, $ty>(f),
                            None => {
                                FreeLibrary(module);
                                return Err(format!("Remote DLL missing {}", $name));
                            }
                        }
                    }};
                }
                return Ok(Self {
                    module,
                    login: symbol!("VBVMR_Login", NoArg),
                    logout: symbol!("VBVMR_Logout", NoArg),
                    run: symbol!("VBVMR_RunVoicemeeter", Run),
                    vm_type: symbol!("VBVMR_GetVoicemeeterType", Type),
                    dirty: symbol!("VBVMR_IsParametersDirty", NoArg),
                    get_float: symbol!("VBVMR_GetParameterFloat", GetFloat),
                    set_float: symbol!("VBVMR_SetParameterFloat", SetFloat),
                    get_string: symbol!("VBVMR_GetParameterStringW", GetString),
                    set_string: symbol!("VBVMR_SetParameterStringW", SetString),
                    count: symbol!("VBVMR_Output_GetDeviceNumber", NoArg),
                    desc: symbol!("VBVMR_Output_GetDeviceDescW", Desc),
                    logged_in: false,
                });
            }
        }
        Err("Voicemeeter Remote DLL was not found. Install Banana first.".into())
    }
    pub fn connect(&mut self) -> Connection {
        if !self.logged_in {
            match unsafe { (self.login)() } {
                0 | 1 => self.logged_in = true,
                -2 => {
                    unsafe {
                        (self.logout)();
                    }
                    return Connection::Unavailable;
                }
                _ => return Connection::Unavailable,
            }
        }
        let mut kind = 0;
        match unsafe { (self.vm_type)(&mut kind) } {
            0 if kind == 2 => {
                if self.sync() && self.get("Bus[0].Gain").is_some() {
                    Connection::Banana
                } else {
                    Connection::Starting
                }
            }
            0 => Connection::OtherEdition,
            -2 => Connection::Absent,
            _ => Connection::Unavailable,
        }
    }
    pub fn launch(&self) -> bool {
        self.logged_in && (banana_process_running() || unsafe { (self.run)(2) == 0 })
    }

    pub fn audio_ready(&self) -> bool {
        self.get("Bus[0].device.sr").is_some_and(|rate| rate > 0.0)
    }
    pub fn reset(&mut self) {
        if self.logged_in {
            unsafe {
                (self.logout)();
            }
            self.logged_in = false;
        }
    }
    pub fn sync(&self) -> bool {
        unsafe { (self.dirty)() >= 0 }
    }
    pub fn get(&self, param: &str) -> Option<f32> {
        let key = CString::new(param).ok()?;
        let mut value = 0.;
        (unsafe { (self.get_float)(key.as_ptr(), &mut value) } == 0 && value.is_finite())
            .then_some(value)
    }
    pub fn set(&self, param: &str, value: f32) -> bool {
        let Ok(key) = CString::new(param) else {
            return false;
        };
        unsafe { (self.set_float)(key.as_ptr(), value) == 0 }
    }
    pub fn output_name(&self) -> Option<String> {
        let mut buf = [0u16; 512];
        let key = b"Bus[0].device.name\0";
        (unsafe { (self.get_string)(key.as_ptr().cast(), buf.as_mut_ptr()) } == 0)
            .then(|| from_wide(&buf))
    }
    pub fn set_output(&self, name: &str) -> bool {
        unsafe {
            (self.set_string)(b"Bus[0].device.wdm\0".as_ptr().cast(), wide(name).as_ptr()) == 0
        }
    }
    pub fn outputs(&self) -> Option<Vec<Device>> {
        let n = unsafe { (self.count)() };
        if n < 0 {
            return None;
        }
        let mut list = vec![];
        for i in 0..n.min(1024) {
            let mut kind = 0;
            let mut name = [0u16; 512];
            let mut id = [0u16; 512];
            if unsafe { (self.desc)(i, &mut kind, name.as_mut_ptr(), id.as_mut_ptr()) } == 0
                && kind == 3
            {
                let name = from_wide(&name);
                let id = from_wide(&id);
                if !id.is_empty()
                    && !name.is_empty()
                    && !name.to_lowercase().contains("voicemeeter")
                    && !list.iter().any(|d: &Device| d.id == id)
                {
                    list.push(Device { name, id });
                }
            }
        }
        Some(list)
    }
}
impl Drop for Remote {
    fn drop(&mut self) {
        self.reset();
        unsafe {
            if !self.module.is_null() {
                FreeLibrary(self.module);
            }
        }
    }
}

// The Remote API can report no server while an independently launched Banana is starting.
fn banana_process_running() -> bool {
    unsafe {
        let mut session = 0;
        if ProcessIdToSessionId(GetCurrentProcessId(), &mut session) == 0 {
            return false;
        }
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut result = Process32FirstW(snapshot, &mut entry);
        let mut found = false;
        while result != 0 {
            let name = from_wide(&entry.szExeFile);
            if name.eq_ignore_ascii_case("voicemeeterpro.exe")
                || name.eq_ignore_ascii_case("voicemeeterpro_x64.exe")
            {
                let mut process_session = 0;
                if ProcessIdToSessionId(entry.th32ProcessID, &mut process_session) != 0
                    && process_session == session
                {
                    found = true;
                    break;
                }
            }
            result = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
        found
    }
}

#[cfg(test)]
pub(crate) mod test_api {
    use super::*;
    use std::{cell::Cell, ffi::CStr, ptr::null_mut};

    thread_local! {
        static A1: Cell<(f32, f32)> = const { Cell::new((0., 0.)) };
        static SPOTIFY: Cell<f32> = const { Cell::new(0.) };
        static OUTPUT: Cell<&'static str> = const { Cell::new("") };
        static SPOTIFY_SENT: Cell<Option<f32>> = const { Cell::new(None) };
        static SENT: Cell<Option<(bool, f32)>> = const { Cell::new(None) };
    }
    pub fn confirm(gain: f32, mute: bool) {
        A1.set((gain, f32::from(u8::from(mute))));
    }
    pub fn confirm_output(name: &'static str, spotify: f32) {
        OUTPUT.set(name);
        SPOTIFY.set(spotify);
    }
    pub fn spotify_sent() -> Option<f32> {
        SPOTIFY_SENT.get()
    }
    pub fn sent() -> Option<(bool, f32)> {
        SENT.get()
    }
    pub fn remote() -> Remote {
        SENT.set(None);
        SPOTIFY_SENT.set(None);
        unsafe extern "system" fn ok() -> i32 {
            0
        }
        unsafe extern "system" fn arg(_: i32) -> i32 {
            0
        }
        unsafe extern "system" fn kind(target: *mut i32) -> i32 {
            *target = 2;
            0
        }
        unsafe extern "system" fn read(key: *const i8, value: *mut f32) -> i32 {
            let (gain, mute) = A1.get();
            *value = match CStr::from_ptr(key).to_bytes() {
                b"Bus[0].Gain" => gain,
                b"Bus[0].Mute" => mute,
                b"Strip[2].Gain" => SPOTIFY.get(),
                _ => return -3,
            };
            0
        }
        unsafe extern "system" fn write(key: *const i8, value: f32) -> i32 {
            let mute = match CStr::from_ptr(key).to_bytes() {
                b"Bus[0].Gain" => false,
                b"Bus[0].Mute" => true,
                b"Strip[2].Gain" => {
                    SPOTIFY_SENT.set(Some(value));
                    return 0;
                }
                _ => return -3,
            };
            SENT.set(Some((mute, value)));
            0
        }
        unsafe extern "system" fn get_string(key: *const i8, value: *mut u16) -> i32 {
            if CStr::from_ptr(key).to_bytes() != b"Bus[0].device.name" {
                return -3;
            }
            let name = wide(OUTPUT.get());
            std::ptr::copy_nonoverlapping(name.as_ptr(), value, name.len());
            0
        }
        unsafe extern "system" fn set_string(key: *const i8, _: *const u16) -> i32 {
            if CStr::from_ptr(key).to_bytes() == b"Bus[0].device.wdm" {
                0
            } else {
                -3
            }
        }
        unsafe extern "system" fn desc(_: i32, _: *mut i32, _: *mut u16, _: *mut u16) -> i32 {
            -3
        }
        Remote {
            module: null_mut(),
            login: ok,
            logout: ok,
            run: arg,
            vm_type: kind,
            dirty: ok,
            get_float: read,
            set_float: write,
            get_string,
            set_string,
            count: ok,
            desc,
            logged_in: true,
        }
    }
}
