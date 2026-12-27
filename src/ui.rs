use crate::{
    endpoints::{Endpoints, DEVICE_EVENT},
    model::{self, Device, Settings},
    remote::{wide, Connection, Remote},
    startup,
};
use std::{
    cell::RefCell,
    ptr::{null, null_mut},
    sync::atomic::{AtomicBool, AtomicIsize, Ordering},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{LibraryLoader::GetModuleHandleW, Threading::CreateMutexW},
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};

const W: i32 = 540;
const H: i32 = 595;
const MEDIA: u32 = WM_APP + 2;
const TRAY: u32 = WM_APP + 3;
const EXIT: u32 = WM_APP + 4;
const SHOW: u32 = WM_APP + 5;
const HEALTH: usize = 1;
const DEBOUNCE: usize = 2;
const OVERLAY_TIMER: usize = 3;
const RECHECK: usize = 4;
const HOTKEY_ID: i32 = 1;
const CABLE_STRIP: u32 = 2;
const BG: u32 = 0x101216;
const CARD: u32 = 0x191d24;
const BORDER: u32 = 0x303743;
const FG: u32 = 0xf0f4fb;
const SUB: u32 = 0x9aa6b8;
const BLUE: u32 = 0x65aaff;
const GREEN: u32 = 0x65d6ae;
const RED: u32 = 0xff8b9a;

static HOOK_TARGET: AtomicIsize = AtomicIsize::new(0);
static TAKE_MEDIA: AtomicBool = AtomicBool::new(false);
static MUTE_HELD: AtomicBool = AtomicBool::new(false);
thread_local! {static APP:RefCell<Option<App>>=const{RefCell::new(None)};}

struct App {
    window: HWND,
    overlay: HWND,
    icon: HICON,
    hook: HHOOK,
    endpoints: Option<Endpoints>,
    remote: Option<Remote>,
    settings: Settings,
    list: Vec<Device>,
    available: [bool; 2],
    connected: bool,
    requested: usize,
    active: Option<usize>,
    pending: Option<(usize, Instant)>,
    failed: Option<usize>,
    volume: u32,
    muted: bool,
    mic_muted: bool,
    mic_b2: Option<bool>,
    cable_b2: Option<bool>,
    gate: f32,
    settings_page: bool,
    status: String,
    taskbar_created: u32,
    hotkey_ok: bool,
    tray_ok: bool,
    launch_at: Option<Instant>,
    probe_started: Instant,
    health_ms: u32,
    silent_start: bool,
    early_startup: Option<bool>,
    last_load: Instant,
    spotify_pending: bool,
    dragging: bool,
    overlay_label: String,
    last_volume_write: Option<Instant>,
    overlay_start: Option<Instant>,
}
impl App {
    fn new(
        window: HWND,
        overlay: HWND,
        icon: HICON,
        background: bool,
        settings: Settings,
        audio: AudioStartup,
    ) -> Self {
        let spotify_pending = background && settings.spotify;
        Self {
            window,
            overlay,
            icon,
            hook: null_mut(),
            endpoints: Endpoints::new(window),
            remote: audio.remote,
            settings,
            list: vec![],
            available: [false; 2],
            connected: false,
            requested: 0,
            active: None,
            pending: None,
            failed: None,
            volume: 100,
            muted: false,
            mic_muted: false,
            mic_b2: None,
            cable_b2: None,
            gate: 0.,
            settings_page: false,
            status: audio.status,
            taskbar_created: unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) },
            hotkey_ok: false,
            tray_ok: false,
            launch_at: audio.launch_at,
            probe_started: Instant::now(),
            health_ms: 0,
            silent_start: background,
            early_startup: None,
            last_load: Instant::now(),
            spotify_pending,
            dragging: false,
            overlay_label: String::new(),
            last_volume_write: None,
            overlay_start: None,
        }
    }
    fn save(&mut self) {
        if let Err(e) = self.settings.save() {
            self.status = format!("Settings not saved: {e}");
        }
    }
    fn repaint(&self) {
        unsafe {
            if IsWindowVisible(self.window) != 0 {
                InvalidateRect(self.window, null(), 0);
            }
        }
    }
    fn set_media(&mut self) {
        let enabled = self.connected && self.settings.media;
        unsafe {
            if enabled && self.hook.is_null() {
                self.hook =
                    SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard), GetModuleHandleW(null()), 0);
            } else if !enabled && !self.hook.is_null() && UnhookWindowsHookEx(self.hook) != 0 {
                self.hook = null_mut();
            }
        }
        TAKE_MEDIA.store(enabled && !self.hook.is_null(), Ordering::Release);
        if !enabled {
            MUTE_HELD.store(false, Ordering::Relaxed);
        }
    }
    fn register_hotkey(&mut self) {
        unsafe {
            UnregisterHotKey(self.window, HOTKEY_ID);
            let key = [b'S', b'K', b'J'][self.settings.hotkey as usize] as u32;
            self.hotkey_ok = RegisterHotKey(
                self.window,
                HOTKEY_ID,
                MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                key,
            ) != 0;
        }
    }
    fn check(&mut self) {
        if !self.tray_ok {
            self.add_tray();
        }
        let visible = unsafe { IsWindowVisible(self.window) != 0 };
        let before = visible.then(|| (self.display_state(), self.status.clone()));
        if self.remote.is_none() && self.last_load.elapsed() >= Duration::from_secs(10) {
            self.last_load = Instant::now();
            match Remote::load() {
                Ok(r) => self.remote = Some(r),
                Err(e) => self.status = e,
            }
        }
        let was = self.connected;
        let connection = self.remote.as_mut().map(Remote::connect);
        self.connected = matches!(connection, Some(Connection::Banana));
        self.set_media();
        if !self.connected {
            if was {
                self.probe_started = Instant::now();
                self.status = "Banana disconnected. Reconnecting…".into();
                self.active = None;
                self.pending = None;
                self.failed = None;
                self.available = [false; 2];
                self.mic_b2 = None;
                self.cable_b2 = None;
            }
            if matches!(connection, Some(Connection::OtherEdition)) {
                self.status = "Voicemeeter Banana is required".into();
            } else if matches!(connection, Some(Connection::Starting)) {
                self.status = "Waiting for the Banana audio engine…".into();
            } else if matches!(connection, Some(Connection::Unavailable)) {
                self.status = "Waiting for the Voicemeeter Remote API…".into();
                if let Some(r) = self.remote.as_mut() {
                    r.reset();
                }
            } else if matches!(connection, Some(Connection::Absent))
                && self.settings.launch
                && self
                    .launch_at
                    .map_or(true, |t| t.elapsed() > Duration::from_secs(30))
            {
                if let Some(r) = self.remote.as_ref() {
                    self.status = request_banana(r);
                    self.launch_at = Some(Instant::now());
                }
            }
            self.schedule_health();
            if before.is_some_and(|(state, status)| {
                state != self.display_state() || status != self.status
            }) {
                self.repaint();
            }
            return;
        }
        self.launch_at = None;
        if !was {
            self.status = "Banana connected".into();
            if let Some(gate) = self.settings.gate {
                if !self
                    .remote
                    .as_ref()
                    .unwrap()
                    .set(&self.mic_param("Gate"), gate)
                {
                    self.status = "Could not restore saved noise gate".into();
                }
            }
        }
        self.read_parameters();
        if !was || self.endpoints.as_ref().map_or(true, |e| !e.subscribed) {
            self.refresh_devices();
        }
        if self.spotify_pending && self.settings.spotify && self.pending.is_none() {
            let desired = model::choose(
                self.requested,
                self.active,
                self.available,
                self.settings.auto,
                self.settings.restore,
            );
            let output_confirmed = match desired {
                Some(i) => self.active == Some(i),
                None => {
                    self.active.is_some_and(|i| self.available[i])
                        || self.settings.devices.iter().all(Option::is_none)
                }
            };
            if output_confirmed && self.remote.as_ref().is_some_and(Remote::audio_ready) {
                let result = unsafe {
                    ShellExecuteW(
                        self.window,
                        wide("open").as_ptr(),
                        wide("spotify:").as_ptr(),
                        null(),
                        null(),
                        SW_SHOWNOACTIVATE,
                    )
                };
                if result as isize <= 32 {
                    self.status = "Could not launch Spotify".into();
                }
                self.spotify_pending = false;
            }
        }
        if self.pending.is_none() {
            self.silent_start = false;
        }
        self.schedule_health();
        if before
            .is_some_and(|(state, status)| state != self.display_state() || status != self.status)
        {
            self.repaint();
        }
    }
    fn schedule_health(&mut self) {
        let waiting = !self.connected || (self.spotify_pending && self.settings.spotify);
        let elapsed = self.probe_started.elapsed();
        let interval = if self.pending.is_some() || (waiting && elapsed < Duration::from_secs(4)) {
            125
        } else if waiting && elapsed < Duration::from_secs(12) {
            500
        } else {
            3000
        };
        if self.health_ms != interval
            && unsafe { SetTimer(self.window, HEALTH, interval, None) } != 0
        {
            self.health_ms = interval;
        }
    }
    fn update_startup(&mut self, mode: &str) {
        match startup::task(mode) {
            Ok(enabled) => self.early_startup = Some(enabled),
            Err(error) => {
                self.status = format!("Early startup: {error}");
                self.early_startup = None;
            }
        }
    }
    fn open_settings(&mut self) {
        self.settings_page = true;
        self.update_startup("status");
    }
    fn display_state(
        &self,
    ) -> (
        bool,
        bool,
        Option<usize>,
        u32,
        bool,
        bool,
        f32,
        Option<bool>,
        Option<bool>,
    ) {
        (
            self.connected,
            self.hook.is_null(),
            self.active,
            self.volume,
            self.muted,
            self.mic_muted,
            self.gate,
            self.mic_b2,
            self.cable_b2,
        )
    }
    fn mic_param(&self, p: &str) -> String {
        format!("Strip[{}].{p}", self.settings.mic_strip)
    }
    fn read_parameters(&mut self) {
        let Some(r) = self.remote.as_ref() else {
            return;
        };
        if !r.sync() {
            return;
        }
        if !self.dragging
            && self
                .last_volume_write
                .map_or(true, |t| t.elapsed() > Duration::from_millis(350))
        {
            if let Some(g) = r.get("Bus[0].Gain") {
                self.volume = model::gain_to_percent(g);
            }
        }
        if let Some(m) = r.get("Bus[0].Mute") {
            self.muted = m >= 0.5;
        }
        if let Some(m) = r.get(&self.mic_param("Mute")) {
            self.mic_muted = m >= 0.5;
        }
        self.cable_b2 = r.get("Strip[2].B2").map(|value| value >= 0.5);
        self.mic_b2 = if self.settings.mic_strip == CABLE_STRIP {
            self.cable_b2
        } else {
            r.get(&self.mic_param("B2")).map(|value| value >= 0.5)
        };
        if let Some(g) = r.get(&self.mic_param("Gate")) {
            self.gate = g;
        }
        let found =
            r.output_name().map(|name| {
                self.settings.devices.iter().enumerate().position(|(i, d)| {
                    self.available[i] && d.as_ref().is_some_and(|d| d.name == name)
                })
            });
        if let Some((target, when)) = self.pending {
            if found == Some(Some(target)) {
                self.active = Some(target);
                self.pending = None;
                self.failed = None;
                self.status = format!("{} is active", ["Primary", "Secondary"][target]);
                if !self.silent_start {
                    self.show_overlay();
                }
            } else if when.elapsed() >= Duration::from_secs(8) {
                self.pending = None;
                self.active = found.flatten();
                self.failed = Some(target);
                self.status = "Output selection not confirmed by Banana".into();
            }
        } else if let Some(found) = found {
            self.active = found;
        }
    }
    fn refresh_devices(&mut self) {
        if !self.connected {
            return;
        }
        let Some(devices) = self.remote.as_ref().and_then(Remote::outputs) else {
            self.status = "Device list temporarily unavailable".into();
            return;
        };
        self.list = devices
            .into_iter()
            .filter(|d| self.endpoints.as_ref().and_then(|e| e.active(&d.id)) != Some(false))
            .collect();
        let old_available = self.available;
        self.available = std::array::from_fn(|i| {
            self.settings.devices[i]
                .as_ref()
                .is_some_and(|saved| self.list.iter().any(|d| d.id == saved.id))
        });
        if old_available != self.available {
            self.failed = None;
        }
        for i in 0..2 {
            if let Some(saved) = self.settings.devices[i].as_mut() {
                if let Some(current) = self.list.iter().find(|d| d.id == saved.id) {
                    saved.name = current.name.clone();
                }
            }
        }
        if self.pending.is_some_and(|(i, _)| !self.available[i]) {
            self.pending = None;
        }
        self.read_parameters();
        if self.pending.is_none() {
            let desired = model::choose(
                self.requested,
                self.active,
                self.available,
                self.settings.auto,
                self.settings.restore,
            );
            if let Some(i) = desired {
                if self.active != Some(i) && self.failed != Some(i) {
                    self.switch(i, false);
                }
            } else if self.settings.auto
                && self.settings.devices.iter().any(Option::is_some)
                && !self.available.iter().any(|x| *x)
            {
                self.status = "Neither preferred output is available".into();
            }
        }
        self.repaint();
    }
    fn switch(&mut self, i: usize, manual: bool) {
        if !self.connected || !self.available[i] {
            self.status = "Selected device is unavailable".into();
            self.repaint();
            return;
        }
        let Some(device) = self.settings.devices[i].as_ref() else {
            return;
        };
        if self.list.iter().filter(|d| d.name == device.name).count() != 1 {
            self.status = "Duplicate WDM names; rename one device in Windows".into();
            self.repaint();
            return;
        }
        if manual {
            self.requested = i;
            self.failed = None;
        }
        if self.active == Some(i) && self.pending.is_none() {
            return;
        }
        if self
            .remote
            .as_ref()
            .is_some_and(|r| r.set_output(&device.name))
        {
            self.pending = Some((i, Instant::now()));
            self.status = format!("Switching to {}…", device.name);
            self.schedule_health();
        } else {
            self.failed = Some(i);
            self.status = "Banana rejected the output selection".into();
        }
        self.repaint();
    }
    fn toggle_output(&mut self) {
        let current = self
            .pending
            .map(|p| p.0)
            .or(self.active)
            .unwrap_or(self.requested);
        self.switch(1 - current, true);
    }
    fn set_volume(&mut self, percent: u32, osd: bool) {
        if !self.connected || (self.dragging && percent == self.volume) {
            return;
        }
        if self
            .remote
            .as_ref()
            .is_some_and(|r| r.set("Bus[0].Gain", model::percent_to_gain(percent)))
        {
            self.volume = percent.min(100);
            self.last_volume_write = Some(Instant::now());
            if osd {
                self.show_overlay();
            }
        } else {
            self.status = "Banana rejected volume change".into();
        }
        self.repaint();
    }
    fn media_key(&mut self, key: u32) {
        if !self.connected {
            return;
        }
        self.read_parameters();
        match key {
            0xad => self.toggle_mute(true),
            0xae => self.set_volume(self.volume.saturating_sub(self.settings.step), true),
            0xaf => self.set_volume((self.volume + self.settings.step).min(100), true),
            _ => {}
        }
    }
    fn toggle_mute(&mut self, osd: bool) {
        if self.connected
            && self
                .remote
                .as_ref()
                .is_some_and(|r| r.set("Bus[0].Mute", if self.muted { 0. } else { 1. }))
        {
            self.muted = !self.muted;
            if osd {
                self.show_overlay();
            }
        }
        self.repaint();
    }
    fn toggle_mic(&mut self) {
        if self.connected
            && self.remote.as_ref().is_some_and(|r| {
                r.set(
                    &self.mic_param("Mute"),
                    if self.mic_muted { 0. } else { 1. },
                )
            })
        {
            self.mic_muted = !self.mic_muted;
        }
        self.repaint();
    }
    fn toggle_b2(&mut self, strip: u32) {
        if !self.connected {
            return;
        }
        let Some(remote) = self.remote.as_ref() else {
            return;
        };
        let param = format!("Strip[{strip}].B2");
        // Refresh before inverting so a recent Banana-side edit takes precedence.
        if !remote.sync() {
            return;
        }
        let Some(value) = remote.get(&param) else {
            self.status = "Could not read B2 routing".into();
            self.repaint();
            return;
        };
        let enabled = value < 0.5;
        if remote.set(&param, if enabled { 1.0 } else { 0.0 }) {
            if strip == self.settings.mic_strip {
                self.mic_b2 = Some(enabled);
            }
            if strip == CABLE_STRIP {
                self.cable_b2 = Some(enabled);
            }
        } else {
            self.status = "Banana rejected the B2 change".into();
        }
        self.repaint();
    }
    fn gate_adjust(&mut self, delta: f32) {
        if !self.connected {
            return;
        }
        let value = (self.gate + delta).clamp(0., 10.);
        if self
            .remote
            .as_ref()
            .is_some_and(|r| r.set(&self.mic_param("Gate"), value))
        {
            self.gate = value;
            self.settings.gate = Some(value);
            self.save();
        }
        self.repaint();
    }
    fn show_overlay(&mut self) {
        unsafe {
            if self.overlay.is_null() {
                return;
            }
            self.overlay_label = self
                .active
                .and_then(|i| self.settings.devices[i].as_ref())
                .map(|d| d.name.clone())
                .unwrap_or_else(|| "Output A1".into());
            let mut cursor: POINT = std::mem::zeroed();
            GetCursorPos(&mut cursor);
            let monitor = if IsWindowVisible(self.window) != 0 {
                MonitorFromWindow(self.window, MONITOR_DEFAULTTONEAREST)
            } else {
                MonitorFromPoint(cursor, MONITOR_DEFAULTTOPRIMARY)
            };
            let mut info: MONITORINFO = std::mem::zeroed();
            info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(monitor, &mut info) == 0 {
                return;
            }
            let work = info.rcWork;
            let mut dpi = 96;
            let mut dpi_y = 96;
            GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
            let dpi = dpi as i32;
            let w = 300 * dpi / 96;
            let h = 94 * dpi / 96;
            let margin = 20 * dpi / 96;
            let already_visible = IsWindowVisible(self.overlay) != 0;
            self.overlay_start = Some(
                Instant::now()
                    - if already_visible {
                        Duration::from_millis(110)
                    } else {
                        Duration::ZERO
                    },
            );
            SetLayeredWindowAttributes(
                self.overlay,
                0,
                if already_visible { 255 } else { 0 },
                LWA_ALPHA,
            );
            SetWindowPos(
                self.overlay,
                HWND_TOPMOST,
                work.right - w - margin,
                work.bottom - h - margin,
                w,
                h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            InvalidateRect(self.overlay, null(), 0);
            SetTimer(self.window, OVERLAY_TIMER, 16, None);
        }
    }
    fn device_menu(&mut self, i: usize) {
        unsafe {
            self.refresh_devices();
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return;
            }
            AppendMenuW(menu, MF_STRING, 1, wide("Clear selection").as_ptr());
            let mut choices = vec![];
            for d in &self.list {
                if self.settings.devices[1 - i]
                    .as_ref()
                    .is_some_and(|other| other.id == d.id)
                {
                    continue;
                }
                choices.push(d.clone());
                AppendMenuW(menu, MF_STRING, 100 + choices.len(), wide(&d.name).as_ptr());
            }
            let mut p: POINT = std::mem::zeroed();
            GetCursorPos(&mut p);
            let result = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                p.x,
                p.y,
                0,
                self.window,
                null(),
            );
            DestroyMenu(menu);
            if result == 1 {
                self.settings.devices[i] = None;
            } else if result >= 101 {
                if let Some(d) = choices.get(result as usize - 101) {
                    self.settings.devices[i] = Some(d.clone());
                }
            } else {
                return;
            }
            self.save();
            self.active = None;
            self.failed = None;
            self.refresh_devices();
        }
    }
    fn click(&mut self, x: i32, y: i32) {
        if y < 76 && x > 430 {
            if self.settings_page {
                self.settings_page = false;
            } else {
                self.open_settings();
            }
            self.repaint();
            return;
        }
        if self.settings_page {
            match y {
                96..=138 => self.device_menu(0),
                146..=188 => self.device_menu(1),
                202..=235 => {
                    self.settings.auto = !self.settings.auto;
                    self.save();
                    self.refresh_devices();
                }
                237..=270 => {
                    self.settings.restore = !self.settings.restore;
                    self.save();
                    self.refresh_devices();
                }
                272..=305 => {
                    self.settings.media = !self.settings.media;
                    self.set_media();
                    self.save();
                }
                307..=340 => {
                    self.settings.hotkey = (self.settings.hotkey + 1) % 3;
                    self.register_hotkey();
                    self.save();
                }
                342..=375 => {
                    self.settings.step = if self.settings.step >= 10 {
                        1
                    } else {
                        self.settings.step + 1
                    };
                    self.save();
                }
                377..=410 => {
                    self.settings.mic_strip = (self.settings.mic_strip + 1) % 3;
                    self.mic_b2 = None;
                    self.settings.gate = None;
                    self.save();
                    self.read_parameters();
                }
                412..=445 => {
                    if x >= 410 {
                        self.gate_adjust(if x >= 464 { 0.5 } else { -0.5 });
                    }
                }
                447..=480 => {
                    self.settings.launch = !self.settings.launch;
                    self.save();
                }
                482..=515 => {
                    self.settings.spotify = !self.settings.spotify;
                    self.save();
                }
                517..=550 => {
                    let mode = if self.early_startup == Some(true) {
                        "disable"
                    } else {
                        "enable"
                    };
                    self.update_startup(mode);
                }
                _ => {}
            }
        } else {
            if (106..224).contains(&y) {
                let i = if x >= 270 { 1 } else { 0 };
                if self.settings.devices[i].is_none() {
                    self.open_settings();
                } else {
                    self.switch(i, true);
                }
            } else if (260..305).contains(&y) && x > 420 {
                self.toggle_mute(false);
            } else if (315..357).contains(&y) && (40..=500).contains(&x) {
                self.dragging = true;
                unsafe {
                    SetCapture(self.window);
                }
                self.slider(x);
            } else if (404..441).contains(&y) && (403..=500).contains(&x) {
                self.toggle_mic();
            } else if (404..441).contains(&y) && (313..=388).contains(&x) {
                self.toggle_b2(self.settings.mic_strip);
            } else if (490..527).contains(&y) && (425..=500).contains(&x) {
                self.toggle_b2(CABLE_STRIP);
            }
        }
        self.repaint();
    }
    fn slider(&mut self, x: i32) {
        let p = ((x - 44) * 100 / 452).clamp(0, 100) as u32;
        self.set_volume(p, false);
    }
    fn add_tray(&mut self) {
        unsafe {
            let mut data: NOTIFYICONDATAW = std::mem::zeroed();
            data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            data.hWnd = self.window;
            data.uID = 1;
            data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            data.uCallbackMessage = TRAY;
            data.hIcon = self.icon;
            for (slot, ch) in data.szTip.iter_mut().zip(wide("Knob · Audio controller")) {
                *slot = ch;
            }
            self.tray_ok = Shell_NotifyIconW(NIM_ADD, &data) != 0;
        }
    }
    fn tray_menu(&mut self) {
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return;
            }
            AppendMenuW(menu, MF_STRING, 1, wide("Open Knob").as_ptr());
            AppendMenuW(menu, MF_STRING, 2, wide("Switch output").as_ptr());
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            AppendMenuW(menu, MF_STRING, 3, wide("Exit").as_ptr());
            let mut p: POINT = std::mem::zeroed();
            GetCursorPos(&mut p);
            SetForegroundWindow(self.window);
            let choice = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                p.x,
                p.y,
                0,
                self.window,
                null(),
            );
            DestroyMenu(menu);
            PostMessageW(self.window, WM_NULL, 0, 0);
            match choice {
                1 => {
                    ShowWindow(self.window, SW_RESTORE);
                    SetForegroundWindow(self.window);
                    self.repaint();
                }
                2 => self.toggle_output(),
                3 => {
                    PostMessageW(self.window, EXIT, 0, 0);
                }
                _ => {}
            }
        }
    }
}
impl Drop for App {
    fn drop(&mut self) {
        unsafe {
            TAKE_MEDIA.store(false, Ordering::Release);
            HOOK_TARGET.store(0, Ordering::Release);
            if !self.hook.is_null() {
                UnhookWindowsHookEx(self.hook);
            }
            UnregisterHotKey(self.window, HOTKEY_ID);
            let mut data: NOTIFYICONDATAW = std::mem::zeroed();
            data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            data.hWnd = self.window;
            data.uID = 1;
            Shell_NotifyIconW(NIM_DELETE, &data);
        }
    }
}

unsafe extern "system" fn keyboard(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 && TAKE_MEDIA.load(Ordering::Acquire) {
        let key = &*(l as *const KBDLLHOOKSTRUCT);
        if (0xad..=0xaf).contains(&key.vkCode) && key.flags & LLKHF_INJECTED == 0 {
            if w == WM_KEYDOWN as usize || w == WM_SYSKEYDOWN as usize {
                if key.vkCode == 0xad && MUTE_HELD.swap(true, Ordering::Relaxed) {
                    return 1;
                }
                if PostMessageW(
                    HOOK_TARGET.load(Ordering::Acquire) as HWND,
                    MEDIA,
                    key.vkCode as usize,
                    0,
                ) != 0
                {
                    return 1;
                }
            } else if w == WM_KEYUP as usize || w == WM_SYSKEYUP as usize {
                if key.vkCode == 0xad {
                    MUTE_HELD.store(false, Ordering::Relaxed);
                }
                return 1;
            }
        }
    }
    CallNextHookEx(null_mut(), code, w, l)
}
fn rgb(c: u32) -> u32 {
    ((c & 0xff0000) >> 16) | (c & 0xff00) | ((c & 0xff) << 16)
}
struct Canvas {
    dc: HDC,
    sx: f32,
    sy: f32,
}
impl Canvas {
    fn rect(&self, x: i32, y: i32, w: i32, h: i32) -> RECT {
        RECT {
            left: (x as f32 * self.sx) as i32,
            top: (y as f32 * self.sy) as i32,
            right: ((x + w) as f32 * self.sx) as i32,
            bottom: ((y + h) as f32 * self.sy) as i32,
        }
    }
    fn fill(&self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        unsafe {
            let b = CreateSolidBrush(rgb(c));
            FillRect(self.dc, &self.rect(x, y, w, h), b);
            DeleteObject(b);
        }
    }
    fn rounded(&self, x: i32, y: i32, w: i32, h: i32, r: i32, c: u32, border: u32) {
        unsafe {
            let b = CreateSolidBrush(rgb(c));
            let p = CreatePen(PS_SOLID, 1, rgb(border));
            let ob = SelectObject(self.dc, b);
            let op = SelectObject(self.dc, p);
            let a = self.rect(x, y, w, h);
            RoundRect(
                self.dc,
                a.left,
                a.top,
                a.right,
                a.bottom,
                (r as f32 * self.sx) as i32,
                (r as f32 * self.sy) as i32,
            );
            SelectObject(self.dc, ob);
            SelectObject(self.dc, op);
            DeleteObject(b);
            DeleteObject(p);
        }
    }
    fn text(&self, x: i32, y: i32, w: i32, h: i32, s: &str, size: i32, color: u32, bold: bool) {
        unsafe {
            let f = CreateFontW(
                -((size as f32 * self.sy) as i32),
                0,
                0,
                0,
                if bold { 600 } else { 400 },
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32,
                DEFAULT_PITCH as u32,
                wide("Segoe UI").as_ptr(),
            );
            let old = SelectObject(self.dc, f);
            SetTextColor(self.dc, rgb(color));
            SetBkMode(self.dc, TRANSPARENT as i32);
            let mut rect = self.rect(x, y, w, h);
            let data = wide(s);
            DrawTextW(
                self.dc,
                data.as_ptr(),
                (data.len() - 1) as i32,
                &mut rect,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            SelectObject(self.dc, old);
            DeleteObject(f);
        }
    }
    fn button(&self, x: i32, y: i32, w: i32, h: i32, label: &str, selected: bool) {
        self.rounded(
            x,
            y,
            w,
            h,
            12,
            if selected { 0x203a55 } else { 0x252b35 },
            if selected { BLUE } else { BORDER },
        );
        self.text(
            x + 12,
            y,
            w - 20,
            h,
            label,
            14,
            if selected { BLUE } else { FG },
            true,
        );
    }
    fn toggle(&self, x: i32, y: i32, on: bool) {
        let c = if on { BLUE } else { 0x424b59 };
        self.rounded(x, y, 40, 22, 22, c, c);
        self.rounded(
            x + if on { 20 } else { 3 },
            y + 3,
            16,
            16,
            16,
            0xf5f7fb,
            0xf5f7fb,
        );
    }
    fn b2_toggle(&self, x: i32, y: i32, enabled: Option<bool>) {
        self.text(
            x,
            y,
            27,
            22,
            "B2",
            14,
            if enabled == Some(true) { BLUE } else { SUB },
            true,
        );
        self.toggle(x + 28, y, enabled == Some(true));
    }
    fn bar(&self, x: i32, y: i32, w: i32, percent: u32) {
        self.rounded(x, y, w, 8, 8, 0x323a48, 0x323a48);
        let fill = w * percent as i32 / 100;
        if fill > 0 {
            self.rounded(x, y, fill.max(2), 8, 8, BLUE, BLUE);
        }
        self.rounded(x + fill - 7, y - 3, 14, 14, 14, FG, FG);
    }
    fn setting(&self, y: i32, title: &str, value: &str) {
        self.text(30, y, 270, 30, title, 15, FG, false);
        self.rounded(310, y + 1, 200, 28, 9, CARD, BORDER);
        self.text(322, y + 1, 180, 28, value, 13, SUB, false);
    }
    fn setting_toggle(&self, y: i32, title: &str, on: bool) {
        self.text(30, y, 420, 30, title, 15, FG, false);
        self.toggle(470, y + 4, on);
    }
}
fn draw_main(c: &Canvas, a: &App) {
    c.fill(0, 0, W, H, BG);
    c.rounded(26, 23, 32, 32, 16, 0x203b57, 0x436e99);
    c.rounded(36, 33, 12, 12, 12, BLUE, BLUE);
    c.text(70, 22, 300, 34, "Knob", 28, FG, true);
    c.button(
        432,
        24,
        82,
        34,
        if a.settings_page { "Back" } else { "Settings" },
        a.settings_page,
    );
    if a.settings_page {
        c.text(30, 75, 480, 22, "PREFERRED OUTPUTS · WDM", 11, SUB, true);
        for i in 0..2 {
            let y = 96 + i as i32 * 50;
            c.rounded(26, y, 488, 42, 12, CARD, BORDER);
            c.text(40, y, 82, 42, ["Primary", "Secondary"][i], 13, SUB, true);
            c.text(
                132,
                y,
                350,
                42,
                a.settings.devices[i]
                    .as_ref()
                    .map(|d| d.name.as_str())
                    .unwrap_or("Choose device…"),
                15,
                FG,
                false,
            );
            c.text(488, y, 20, 42, "›", 22, BLUE, true);
        }
        c.setting_toggle(202, "Automatic failover", a.settings.auto);
        c.setting_toggle(237, "Restore preferred output", a.settings.restore);
        c.setting_toggle(272, "Capture media volume keys", a.settings.media);
        c.setting(
            307,
            "Output switch hotkey",
            &format!(
                "Ctrl + Alt + {}",
                ["S", "K", "J"][a.settings.hotkey as usize]
            ),
        );
        c.setting(
            342,
            "Volume step",
            &format!("{}%  ·  Click to change", a.settings.step),
        );
        c.setting(
            377,
            "Microphone input",
            &format!("Hardware input {}", a.settings.mic_strip + 1),
        );
        c.text(30, 412, 240, 30, "Noise gate preset", 15, FG, false);
        c.text(
            310,
            412,
            88,
            30,
            &format!(
                "{:.1}{}",
                a.gate,
                if a.settings.gate.is_some() {
                    " · saved"
                } else {
                    ""
                }
            ),
            13,
            SUB,
            false,
        );
        c.button(410, 413, 46, 28, "−", false);
        c.button(464, 413, 46, 28, "+", false);
        c.setting_toggle(447, "Start Banana automatically", a.settings.launch);
        c.setting_toggle(
            482,
            "Start Spotify after Banana (login)",
            a.settings.spotify,
        );
        if let Some(enabled) = a.early_startup {
            c.setting_toggle(517, "Early startup", enabled);
        } else {
            c.setting(517, "Early startup", "Click to enable");
        }
    } else {
        c.text(28, 78, 480, 24, "OUTPUT DEVICES", 11, SUB, true);
        for i in 0..2 {
            let x = 26 + i as i32 * 248;
            let on = a.active == Some(i) && a.available[i];
            let pending = a.pending.is_some_and(|p| p.0 == i);
            c.rounded(
                x,
                106,
                240,
                118,
                16,
                if on { 0x152b40 } else { CARD },
                if on { BLUE } else { BORDER },
            );
            c.rounded(
                x + 14,
                120,
                30,
                30,
                10,
                if on { 0x254b70 } else { 0x2a313d },
                if on { 0x254b70 } else { 0x2a313d },
            );
            c.text(
                x + 23,
                120,
                20,
                30,
                if i == 0 { "1" } else { "2" },
                15,
                if on { BLUE } else { SUB },
                true,
            );
            c.text(
                x + 55,
                121,
                173,
                22,
                ["Primary", "Secondary"][i],
                14,
                SUB,
                true,
            );
            c.text(
                x + 14,
                160,
                211,
                25,
                a.settings.devices[i]
                    .as_ref()
                    .map(|d| d.name.as_str())
                    .unwrap_or("Choose output"),
                18,
                FG,
                true,
            );
            c.text(
                x + 14,
                190,
                210,
                24,
                if pending {
                    "Switching…"
                } else if on {
                    "●  Active"
                } else if a.settings.devices[i].is_none() {
                    "Click to configure"
                } else if a.available[i] {
                    "●  Standby"
                } else {
                    "○  Disconnected"
                },
                13,
                if on {
                    GREEN
                } else if a.settings.devices[i].is_some() && !a.available[i] {
                    RED
                } else {
                    SUB
                },
                false,
            );
        }
        c.rounded(26, 242, 488, 128, 17, CARD, BORDER);
        c.text(44, 254, 290, 35, "Master volume", 20, FG, true);
        c.text(44, 286, 220, 22, "Voicemeeter A1", 12, SUB, false);
        c.text(
            312,
            252,
            101,
            48,
            &format!("{}%", if a.muted { 0 } else { a.volume }),
            34,
            BLUE,
            true,
        );
        c.button(
            430,
            263,
            70,
            32,
            if a.muted { "Unmute" } else { "Mute" },
            a.muted,
        );
        c.bar(44, 331, 452, if a.muted { 0 } else { a.volume });
        c.rounded(26, 386, 488, 74, 16, CARD, BORDER);
        c.text(44, 392, 330, 29, "Microphone", 19, FG, true);
        c.text(
            44,
            423,
            325,
            22,
            &format!("Input {}  ·  Gate {:.1}", a.settings.mic_strip + 1, a.gate),
            13,
            SUB,
            false,
        );
        c.b2_toggle(315, 411, a.mic_b2);
        c.button(
            403,
            404,
            97,
            37,
            if a.mic_muted { "Unmute" } else { "Mute" },
            a.mic_muted,
        );
        c.rounded(26, 474, 488, 68, 16, CARD, BORDER);
        c.text(44, 481, 330, 28, "Spotify", 19, FG, true);
        c.text(
            44,
            509,
            325,
            22,
            "VB-CABLE · Hardware input 3",
            13,
            SUB,
            false,
        );
        c.b2_toggle(432, 497, a.cable_b2);
    }
    c.fill(26, 558, 488, 1, BORDER);
    c.rounded(
        29,
        573,
        8,
        8,
        8,
        if a.connected { GREEN } else { RED },
        if a.connected { GREEN } else { RED },
    );
    c.text(44, 564, 352, 26, &a.status, 12, SUB, false);
    let label = if !a.hotkey_ok {
        "Hotkey unavailable".into()
    } else if a.connected && a.settings.media && a.hook.is_null() {
        "Media hook unavailable".into()
    } else {
        format!("Ctrl+Alt+{}", ["S", "K", "J"][a.settings.hotkey as usize])
    };
    c.text(396, 564, 125, 26, &label, 11, SUB, false);
}
fn draw_overlay(c: &Canvas, a: &App) {
    c.fill(0, 0, 300, 94, BG);
    c.rounded(2, 2, 296, 90, 14, CARD, BORDER);
    c.text(16, 10, 208, 26, &a.overlay_label, 14, FG, true);
    c.text(
        233,
        9,
        56,
        28,
        &format!("{}%", if a.muted { 0 } else { a.volume }),
        19,
        BLUE,
        true,
    );
    c.bar(18, 48, 264, if a.muted { 0 } else { a.volume });
    c.text(
        18,
        62,
        265,
        23,
        if a.muted { "Muted" } else { "Master volume" },
        11,
        SUB,
        false,
    );
}
unsafe fn paint(window: HWND, a: Option<&App>, overlay: bool) {
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let dc = BeginPaint(window, &mut ps);
    let mut r: RECT = std::mem::zeroed();
    GetClientRect(window, &mut r);
    let w = r.right.max(1);
    let h = r.bottom.max(1);
    let mem = CreateCompatibleDC(dc);
    let bitmap = CreateCompatibleBitmap(dc, w, h);
    if !mem.is_null() && !bitmap.is_null() {
        let old = SelectObject(mem, bitmap);
        let c = Canvas {
            dc: mem,
            sx: w as f32 / (if overlay { 300 } else { W }) as f32,
            sy: h as f32 / (if overlay { 94 } else { H }) as f32,
        };
        if let Some(a) = a {
            if overlay {
                draw_overlay(&c, a)
            } else {
                draw_main(&c, a)
            }
        } else {
            c.fill(0, 0, W, H, BG);
        }
        BitBlt(dc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
        SelectObject(mem, old);
    }
    if !bitmap.is_null() {
        DeleteObject(bitmap);
    }
    if !mem.is_null() {
        DeleteDC(mem);
    }
    EndPaint(window, &ps);
}
unsafe fn coords(window: HWND, l: LPARAM) -> (i32, i32) {
    let mut r: RECT = std::mem::zeroed();
    GetClientRect(window, &mut r);
    let x = (l as u16 as i16) as i32;
    let y = ((l >> 16) as u16 as i16) as i32;
    (x * W / r.right.max(1), y * H / r.bottom.max(1))
}
unsafe extern "system" fn wndproc(window: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_ERASEBKGND {
        return 1;
    }
    if msg == WM_DESTROY {
        PostQuitMessage(0);
        return 0;
    }
    if msg == WM_DPICHANGED {
        let r = &*(l as *const RECT);
        SetWindowPos(
            window,
            null_mut(),
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        return 0;
    }
    if msg == EXIT {
        let ready = APP.with(|s| s.try_borrow_mut().is_ok());
        if ready {
            APP.with(|s| {
                s.borrow_mut().take();
            });
            DestroyWindow(window);
        } else {
            PostQuitMessage(0);
        }
        return 0;
    }
    let handled = APP.with(|cell| {
        let Ok(mut slot) = cell.try_borrow_mut() else {
            if msg == WM_PAINT {
                paint(window, None, false);
                return true;
            }
            return false;
        };
        if msg == WM_PAINT {
            paint(window, slot.as_ref(), false);
            return true;
        }
        let Some(a) = slot.as_mut() else {
            return false;
        };
        match msg {
            SHOW => {
                ShowWindow(window, SW_RESTORE);
                SetForegroundWindow(window);
                a.repaint();
            }
            msg if msg == a.taskbar_created => {
                a.add_tray();
            }
            WM_CLOSE => {
                if a.tray_ok {
                    ShowWindow(window, SW_HIDE);
                } else {
                    PostMessageW(window, EXIT, 0, 0);
                }
            }
            WM_TIMER => match w {
                HEALTH => a.check(),
                DEBOUNCE => {
                    KillTimer(window, DEBOUNCE);
                    a.refresh_devices();
                    SetTimer(window, RECHECK, 1800, None);
                }
                RECHECK => {
                    KillTimer(window, RECHECK);
                    a.refresh_devices();
                }
                OVERLAY_TIMER => {
                    if let Some(start) = a.overlay_start {
                        let elapsed = start.elapsed().as_millis();
                        if elapsed >= 1550 {
                            KillTimer(window, OVERLAY_TIMER);
                            ShowWindow(a.overlay, SW_HIDE);
                            a.overlay_start = None;
                        } else if elapsed < 110 {
                            SetLayeredWindowAttributes(
                                a.overlay,
                                0,
                                (elapsed * 255 / 110) as u8,
                                LWA_ALPHA,
                            );
                        } else if elapsed < 1370 {
                            SetLayeredWindowAttributes(a.overlay, 0, 255, LWA_ALPHA);
                            SetTimer(window, OVERLAY_TIMER, (1370 - elapsed).max(1) as u32, None);
                        } else {
                            SetLayeredWindowAttributes(
                                a.overlay,
                                0,
                                ((1550 - elapsed) * 255 / 180) as u8,
                                LWA_ALPHA,
                            );
                            SetTimer(window, OVERLAY_TIMER, 16, None);
                        }
                    }
                }
                _ => {}
            },
            DEVICE_EVENT | WM_DEVICECHANGE => {
                SetTimer(window, DEBOUNCE, 550, None);
            }
            MEDIA => a.media_key(w as u32),
            WM_HOTKEY if w == HOTKEY_ID as usize => a.toggle_output(),
            WM_LBUTTONDOWN => {
                let (x, y) = coords(window, l);
                a.click(x, y);
            }
            WM_MOUSEMOVE => {
                if a.dragging {
                    a.slider(coords(window, l).0);
                }
            }
            WM_LBUTTONUP => {
                if a.dragging {
                    a.dragging = false;
                    ReleaseCapture();
                }
            }
            WM_CAPTURECHANGED => a.dragging = false,
            WM_KEYDOWN => match w as u32 {
                0x1b => {
                    if a.settings_page {
                        a.settings_page = false;
                    } else if a.tray_ok {
                        ShowWindow(window, SW_HIDE);
                    }
                    a.repaint();
                }
                0x25 => {
                    a.set_volume(a.volume.saturating_sub(a.settings.step), false);
                }
                0x27 => {
                    a.set_volume((a.volume + a.settings.step).min(100), false);
                }
                0x31 => a.switch(0, true),
                0x32 => a.switch(1, true),
                0x4d => a.toggle_mute(false),
                0x49 => a.toggle_mic(),
                _ => {}
            },
            TRAY => match l as u32 {
                WM_RBUTTONUP => a.tray_menu(),
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                    ShowWindow(window, SW_RESTORE);
                    SetForegroundWindow(window);
                    a.repaint();
                }
                _ => {}
            },
            _ => return false,
        }
        true
    });
    if handled {
        0
    } else {
        DefWindowProcW(window, msg, w, l)
    }
}
unsafe extern "system" fn overlay_proc(window: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_MOUSEACTIVATE => MA_NOACTIVATE as isize,
        WM_PAINT => {
            APP.with(|s| {
                if let Ok(a) = s.try_borrow() {
                    paint(window, a.as_ref(), true);
                } else {
                    paint(window, None, true);
                }
            });
            0
        }
        _ => DefWindowProcW(window, msg, w, l),
    }
}
struct AudioStartup {
    remote: Option<Remote>,
    status: String,
    launch_at: Option<Instant>,
}

impl AudioStartup {
    fn begin(auto_launch: bool) -> Self {
        match Remote::load() {
            Ok(mut remote) => {
                let mut status = "Connecting to Banana…".to_owned();
                let launch_at = if matches!(remote.connect(), Connection::Absent) && auto_launch {
                    status = request_banana(&remote);
                    Some(Instant::now())
                } else {
                    None
                };
                Self {
                    remote: Some(remote),
                    status,
                    launch_at,
                }
            }
            Err(status) => Self {
                remote: None,
                status,
                launch_at: None,
            },
        }
    }
}

fn request_banana(remote: &Remote) -> String {
    if remote.launch() {
        "Starting Voicemeeter Banana…".into()
    } else {
        "Could not start Voicemeeter Banana".into()
    }
}

pub fn run() {
    unsafe {
        let background = std::env::args_os().any(|s| s == "--background");
        let class = wide("KnobMain");
        let mutex = CreateMutexW(null(), 0, wide("Local\\Knob.AudioController").as_ptr());
        if mutex.is_null() {
            return;
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if !background {
                let existing = FindWindowW(class.as_ptr(), null());
                if !existing.is_null() {
                    PostMessageW(existing, SHOW, 0, 0);
                }
            }
            CloseHandle(mutex);
            return;
        }
        let settings = Settings::load();
        let audio = AudioStartup::begin(settings.launch);
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(null());
        // LoadIconW returns a shared resource handle.
        let icon = LoadIconW(instance, 1usize as *const u16);
        let overlay_class = wide("KnobOverlay");
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(wndproc);
        wc.hInstance = instance;
        wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        wc.hIcon = icon;
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        wc.lpfnWndProc = Some(overlay_proc);
        wc.lpszClassName = overlay_class.as_ptr();
        RegisterClassW(&wc);
        let dpi = GetDpiForSystem().max(96);
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: W * dpi as i32 / 96,
            bottom: H * dpi as i32 / 96,
        };
        AdjustWindowRectExForDpi(&mut rect, style, 0, 0, dpi);
        let window = CreateWindowExW(
            0,
            class.as_ptr(),
            wide("Knob").as_ptr(),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            rect.right - rect.left,
            rect.bottom - rect.top,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if window.is_null() {
            CloseHandle(mutex);
            return;
        }
        let overlay = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_LAYERED,
            overlay_class.as_ptr(),
            wide("Knob volume").as_ptr(),
            WS_POPUP,
            0,
            0,
            300,
            94,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        let mut app = App::new(window, overlay, icon, background, settings, audio);
        HOOK_TARGET.store(window as isize, Ordering::Release);
        app.register_hotkey();
        app.add_tray();
        APP.with(|s| *s.borrow_mut() = Some(app));
        APP.with(|s| {
            if let Some(a) = s.borrow_mut().as_mut() {
                a.check();
            }
        });
        if !background {
            ShowWindow(window, SW_SHOW);
        }
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        APP.with(|s| {
            s.borrow_mut().take();
        });
        if !overlay.is_null() {
            DestroyWindow(overlay);
        }
        if IsWindow(window) != 0 {
            DestroyWindow(window);
        }
        CloseHandle(mutex);
    }
}
