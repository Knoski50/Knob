use crate::{
    endpoints::{Endpoints, DEVICE_EVENT},
    model::{self, Binding, Device, Settings},
    remote::{wide, Connection, Remote},
    startup,
};
use std::{
    cell::RefCell,
    collections::HashMap,
    ptr::{null, null_mut},
    sync::atomic::{AtomicBool, AtomicIsize, Ordering},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{
        Dwm::{
            DwmGetColorizationColor, DwmSetWindowAttribute, DWMWA_BORDER_COLOR,
            DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
        },
        Gdi::*,
    },
    System::{LibraryLoader::GetModuleHandleW, Threading::CreateMutexW},
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};

const W: i32 = 860;
const H: i32 = 625;
const PROFILE_SAVE: usize = 7;
const FOOTER: Area = Area(28, 594, 804, 28);
const SPOTIFY_WAVE: Area = Area(455, 480, 357, 78);
const MEDIA: u32 = WM_APP + 2;
const TRAY: u32 = WM_APP + 3;
const EXIT: u32 = WM_APP + 4;
const SHOW: u32 = WM_APP + 5;
const HEALTH: usize = 1;
const DEBOUNCE: usize = 2;
const OVERLAY_TIMER: usize = 3;
const RECHECK: usize = 4;
const HOTKEY_ID: i32 = 10;
const VOLUME_TIMER: usize = 5;
const RELEASE_TIMER: usize = 6;
const WM_MOUSELEAVE: u32 = 0x02a3;
const STARTUP_RESULT: u32 = WM_APP + 6;
const OVERLAY_W: i32 = 336;
const OVERLAY_H: i32 = 108;
const WAVE: Area = Area(48, 277, 764, 92);
const BIND_NAMES: [&str; 5] = [
    "Increase master volume",
    "Decrease master volume",
    "Toggle master mute",
    "Show / hide Knob",
    "Switch output",
];

#[derive(Clone, Copy, PartialEq, Eq)]
struct Area(i32, i32, i32, i32);
impl Area {
    fn contains(self, x: i32, y: i32) -> bool {
        x >= self.0 && x < self.0 + self.2 && y >= self.1 && y < self.1 + self.3
    }
}

#[derive(Default, Clone, Copy)]
struct AudioChange {
    volume: Option<u32>,
    mute: Option<bool>,
    spotify: Option<u32>,
}
impl AudioChange {
    fn empty(self) -> bool {
        self.volume.is_none() && self.mute.is_none() && self.spotify.is_none()
    }
}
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
    hotkeys_ok: [bool; 5],
    keybinds_page: bool,
    recording: Option<usize>,
    hovered: Option<Area>,
    pressed: Option<Area>,
    release_start: Option<Instant>,
    cursor_wave: Option<i32>,
    tracking_mouse: bool,
    startup_job: Option<Receiver<Result<bool, String>>>,
    tray_ok: bool,
    launch_at: Option<Instant>,
    probe_started: Instant,
    health_ms: u32,
    early_startup: Option<bool>,
    last_load: Instant,
    spotify_pending: bool,
    dragging: Option<Area>,
    spotify_volume: Option<u32>,
    profile_id: Option<String>,
    profile_dirty: bool,
    profile_restore: Option<[u32; 2]>,
    boost_switch: Option<(usize, Instant)>,
    palette: Palette,
    wheel_delta: i32,
    overlay_label: String,
    a1_known: bool,
    audio_queue: AudioChange,
    audio_flight: Option<(AudioChange, Instant)>,
    overlay_start: Option<Instant>,
    overlay_fading_in: bool,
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
        let palette = Palette::current(settings.fixed_blue);
        let spotify_pending = background && settings.spotify;
        Self {
            window,
            overlay,
            icon,
            hook: null_mut(),
            endpoints: if window.is_null() {
                None
            } else {
                Endpoints::new(window)
            },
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
            hotkeys_ok: [false; 5],
            keybinds_page: false,
            recording: None,
            hovered: None,
            pressed: None,
            release_start: None,
            cursor_wave: None,
            tracking_mouse: false,
            startup_job: None,
            tray_ok: false,
            launch_at: audio.launch_at,
            probe_started: Instant::now(),
            health_ms: 0,
            early_startup: None,
            last_load: Instant::now(),
            spotify_pending,
            dragging: None,
            spotify_volume: None,
            profile_id: None,
            profile_dirty: false,
            profile_restore: None,
            boost_switch: None,
            palette,
            wheel_delta: 0,
            overlay_label: String::new(),
            a1_known: false,
            audio_queue: AudioChange::default(),
            audio_flight: None,
            overlay_start: None,
            overlay_fading_in: false,
        }
    }
    fn save(&mut self) {
        match self.settings.save() {
            Ok(()) => self.profile_dirty = false,
            Err(e) => self.status = format!("Settings not saved: {e}"),
        }
    }
    fn repaint(&self) {
        unsafe {
            if IsWindowVisible(self.window) != 0 && IsIconic(self.window) == 0 {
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
    fn unregister_hotkeys(&mut self) {
        for (i, registered) in self.hotkeys_ok.iter_mut().enumerate() {
            if *registered {
                unsafe {
                    UnregisterHotKey(self.window, HOTKEY_ID + i as i32);
                }
                *registered = false;
            }
        }
    }
    fn register_binding(&self, index: usize, binding: Binding) -> bool {
        let repeat = if index < 2 { 0 } else { MOD_NOREPEAT };
        unsafe {
            RegisterHotKey(
                self.window,
                HOTKEY_ID + index as i32,
                binding.modifiers | repeat,
                binding.key,
            ) != 0
        }
    }
    fn register_hotkeys(&mut self) {
        self.unregister_hotkeys();
        for (i, binding) in self.settings.bindings.into_iter().enumerate() {
            self.hotkeys_ok[i] = binding.is_some_and(|b| self.register_binding(i, b));
        }
    }
    fn finish_binding(&mut self, key: u32) {
        let Some(index) = self.recording else { return };
        if matches!(key, 0x10..=0x12 | 0x5b..=0x5c | 0xa0..=0xa5) {
            return;
        }
        let down = |vk| unsafe { GetKeyState(vk) < 0 };
        let modifiers = u32::from(down(0x12))
            | (u32::from(down(0x11)) << 1)
            | (u32::from(down(0x10)) << 2)
            | (u32::from(down(0x5b) || down(0x5c)) << 3);
        let binding = Binding::new(modifiers, key);
        self.recording = None;
        if key != 0x1b {
            if self
                .settings
                .bindings
                .iter()
                .enumerate()
                .any(|(i, b)| i != index && *b == Some(binding))
                || !self.register_binding(index, binding)
            {
                self.status = "Shortcut already in use or reserved by Windows".into();
            } else {
                unsafe {
                    UnregisterHotKey(self.window, HOTKEY_ID + index as i32);
                }
                self.settings.bindings[index] = Some(binding);
                self.save();
            }
        }
        self.register_hotkeys();
        self.repaint();
    }
    fn check(&mut self) {
        if !self.tray_ok {
            self.add_tray();
        }
        let visible = unsafe { IsWindowVisible(self.window) != 0 && IsIconic(self.window) == 0 };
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
                self.a1_known = false;
                self.spotify_volume = None;
                self.profile_id = None;
                self.profile_restore = None;
                self.boost_switch = None;
                self.audio_queue = AudioChange::default();
                self.audio_flight = None;
                unsafe {
                    KillTimer(self.window, VOLUME_TIMER);
                }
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
        if self.spotify_pending
            && self.settings.spotify
            && self.pending.is_none()
            && self.profile_restore.is_none()
        {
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
        if !self.window.is_null()
            && self.health_ms != interval
            && unsafe { SetTimer(self.window, HEALTH, interval, None) } != 0
        {
            self.health_ms = interval;
        }
    }
    fn update_startup(&mut self, mode: &'static str) {
        if self.startup_job.is_some() {
            return;
        }
        let (send, recv) = mpsc::channel();
        let window = self.window as usize;
        match std::thread::Builder::new().spawn(move || {
            let _ = send.send(startup::task(mode));
            unsafe {
                PostMessageW(window as HWND, STARTUP_RESULT, 0, 0);
            }
        }) {
            Ok(_) => self.startup_job = Some(recv),
            Err(error) => self.status = format!("Early startup: {error}"),
        }
    }
    fn startup_result(&mut self) {
        if let Some(result) = self.startup_job.take().and_then(|job| job.try_recv().ok()) {
            match result {
                Ok(enabled) => self.early_startup = Some(enabled),
                Err(error) => self.status = format!("Early startup: {error}"),
            }
        }
        if self.settings_page && !self.keybinds_page {
            self.invalidate(setting_row(10));
            self.invalidate(FOOTER);
        }
    }
    fn open_settings(&mut self) {
        self.settings_page = true;
        self.keybinds_page = false;
        if self.early_startup.is_none() {
            self.update_startup("status");
        }
    }
    fn display_state(
        &self,
    ) -> (
        bool,
        bool,
        Option<usize>,
        bool,
        f32,
        Option<bool>,
        Option<bool>,
    ) {
        (
            self.connected,
            self.hook.is_null(),
            self.active,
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
        let Some(r) = self.remote.as_ref() else {
            return;
        };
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
        let name = r.output_name();
        let found = name.as_ref().map(|name| {
            self.settings.devices.iter().enumerate().position(|(i, d)| {
                self.available[i]
                    && d.as_ref().is_some_and(|d| d.name == *name)
                    && self.list.iter().filter(|entry| entry.name == *name).count() == 1
            })
        });
        if let Some((target, when)) = self.pending {
            if found == Some(Some(target)) {
                self.active = Some(target);
                self.pending = None;
                self.failed = None;
                self.status = format!("{} is active", ["Primary", "Secondary"][target]);
            } else if when.elapsed() >= Duration::from_secs(8) {
                self.pending = None;
                self.active = found.flatten();
                self.failed = Some(target);
                self.status = "Output selection not confirmed by Banana".into();
            }
        } else if let Some(found) = found {
            self.active = found;
        }
        if self.pending.is_none() && name.is_some() {
            let id = self
                .active
                .and_then(|i| self.settings.devices[i].as_ref())
                .map(|d| d.id.clone());
            if id != self.profile_id {
                self.profile_id = id;
                self.audio_queue = AudioChange::default();
                self.audio_flight = None;
                self.profile_restore = self.profile_id.as_ref().map(|id| {
                    let [master, spotify] = self
                        .settings
                        .profiles
                        .get(id)
                        .copied()
                        .unwrap_or(self.settings.defaults);
                    [
                        master.min(if self.active == Some(0) {
                            model::MASTER_BOOST_MAX
                        } else {
                            100
                        }),
                        spotify,
                    ]
                });
                if let Some([master, spotify]) = self.profile_restore {
                    self.audio_queue.volume = Some(master);
                    self.audio_queue.spotify = Some(spotify);
                }
                self.read_a1(false);
                self.flush_audio();
                if self.audio_flight.is_none()
                    && self.profile_restore.take().is_some_and(|pair| {
                        self.a1_known
                            && self.volume == pair[0]
                            && self.spotify_volume == Some(pair[1])
                    })
                {
                    self.remember_profile();
                }
                self.repaint();
                return;
            }
        }
        self.read_a1(false);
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
        self.apply_auto_output();
        self.repaint();
    }
    fn apply_auto_output(&mut self) {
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
    }
    fn switch(&mut self, i: usize, manual: bool) {
        if self.pending.is_some() || self.profile_restore.is_some() || self.boost_switch.is_some() {
            return;
        }
        self.switch_output(i, manual, false);
    }
    fn switch_output(&mut self, i: usize, manual: bool, attenuated: bool) {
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
        let name = device.name.clone();
        let mut target = self
            .settings
            .profiles
            .get(&device.id)
            .copied()
            .unwrap_or(self.settings.defaults);
        if i != 0 {
            target[0] = target[0].min(100);
        }
        if !attenuated {
            self.read_a1(true);
            self.remember_profile();
        }
        let boosting = self.volume > 100
            || self
                .audio_flight
                .is_some_and(|(change, _)| change.volume.is_some_and(|volume| volume > 100));
        let in_flight = self.audio_flight.is_some();
        self.audio_queue = AudioChange::default();
        self.audio_flight = None;
        let remote = self.remote.as_ref().unwrap();
        let lower = self.a1_known && (target[0] < self.volume || in_flight);
        if lower
            && !remote.set(
                "Bus[0].Gain",
                model::master_to_gain(target[0].min(self.volume).min(if i != 0 && boosting {
                    99
                } else {
                    model::MASTER_BOOST_MAX
                })),
            )
        {
            self.failed = Some(i);
            self.status = "Could not lower A1 gain before switching".into();
            self.repaint();
            return;
        }
        if i != 0 && !attenuated && boosting {
            self.boost_switch = Some((i, Instant::now()));
            self.status = "Reducing A1 gain before switching…".into();
            if !self.window.is_null() {
                unsafe {
                    SetTimer(self.window, VOLUME_TIMER, 35, None);
                }
            }
            self.repaint();
            return;
        }
        if remote.set_output(&name) {
            self.profile_id = None;
            self.pending = Some((i, Instant::now()));
            self.status = format!("Switching to {name}…");
            self.schedule_health();
        } else {
            if lower {
                remote.set("Bus[0].Gain", model::master_to_gain(self.volume));
            }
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
    fn read_a1(&mut self, sync: bool) {
        let Some(remote) = self.remote.as_ref() else {
            return;
        };
        if sync && !remote.sync() {
            return;
        }
        let spotify = remote.get("Strip[2].Gain").map(model::gain_to_percent);
        let spotify_changed = self.spotify_volume != spotify;
        self.spotify_volume = spotify;
        let (Some(gain), Some(mute)) = (remote.get("Bus[0].Gain"), remote.get("Bus[0].Mute"))
        else {
            return;
        };
        let volume = model::gain_to_master(gain);
        let muted = mute >= 0.5;
        let first = !self.a1_known;
        let changed = self.a1_known && (self.volume != volume || self.muted != muted);
        self.a1_known = true;
        self.volume = volume;
        self.muted = muted;
        if (first || changed) && !self.settings_page {
            self.invalidate(Area(28, 207, 804, 178));
        }
        if spotify_changed && !self.settings_page {
            self.invalidate(Area(437, 397, 395, 182));
        }
        if changed && self.pending.is_none() && self.profile_restore.is_none() {
            self.show_overlay();
        }
        if self.pending.is_none()
            && self.profile_restore.is_none()
            && self.boost_switch.is_none()
            && (first || changed || spotify_changed)
        {
            self.remember_profile();
        }
    }
    fn remember_profile(&mut self) {
        let (Some(id), Some(spotify)) = (&self.profile_id, self.spotify_volume) else {
            return;
        };
        let Some(device) = self
            .settings
            .devices
            .iter()
            .flatten()
            .find(|device| device.id == *id)
        else {
            return;
        };
        // A1 can also change outside Knob, between normal device refreshes.
        if self
            .remote
            .as_ref()
            .and_then(Remote::output_name)
            .as_deref()
            != Some(device.name.as_str())
        {
            return;
        }
        let master = if self.active == Some(0) {
            self.volume
        } else {
            self.volume.min(100)
        };
        let values = [master, spotify];
        if self.settings.profiles.get(id) != Some(&values) {
            self.settings.profiles.insert(id.clone(), values);
            self.profile_dirty = true;
            unsafe {
                if !self.window.is_null() {
                    SetTimer(self.window, PROFILE_SAVE, 450, None);
                }
            }
        }
    }
    fn audio_tick(&mut self) {
        self.read_a1(true);
        if let Some((target, since)) = self.boost_switch {
            if since.elapsed() < Duration::from_millis(700) && self.volume >= 100 {
                // Wait for a readback below unity so rounding cannot hide positive gain.
                return;
            }
            self.boost_switch = None;
            if self.volume < 100 {
                self.switch_output(target, false, true);
            } else {
                self.failed = Some(target);
                self.status = "Banana did not confirm safe A1 gain for the switch".into();
                self.repaint();
            }
        }
        if let Some((change, since)) = self.audio_flight {
            let confirmed = change.volume.is_none_or(|v| v == self.volume)
                && change.mute.is_none_or(|m| m == self.muted)
                && change
                    .spotify
                    .is_none_or(|v| Some(v) == self.spotify_volume);
            if !confirmed && since.elapsed() < Duration::from_millis(700) {
                return;
            }
            if !confirmed {
                self.status = "Banana did not confirm the A1 change".into();
                self.invalidate(FOOTER);
            }
            self.audio_flight = None;
            if let Some(pair) = self.profile_restore.take() {
                if confirmed && self.volume == pair[0] && self.spotify_volume == Some(pair[1]) {
                    self.remember_profile();
                }
                self.repaint();
                self.apply_auto_output();
            }
        }
        self.flush_audio();
        if self.audio_flight.is_none() && self.audio_queue.empty() {
            unsafe {
                KillTimer(self.window, VOLUME_TIMER);
            }
        }
    }
    fn flush_audio(&mut self) {
        if self.audio_flight.is_some() || self.pending.is_some() || self.boost_switch.is_some() {
            return;
        }
        let Some(remote) = self.remote.as_ref() else {
            return;
        };
        let mut change = std::mem::take(&mut self.audio_queue);
        let mut rejected = false;
        if let Some(volume) = change.volume {
            let volume = if volume > 100 && !self.primary_matches_remote(remote) {
                100
            } else {
                volume
            };
            change.volume = Some(volume);
            if volume == self.volume {
                change.volume = None;
            } else if !remote.set("Bus[0].Gain", model::master_to_gain(volume)) {
                change.volume = None;
                rejected = true;
            }
        }
        if let Some(mute) = change.mute {
            if mute == self.muted {
                change.mute = None;
            } else if !remote.set("Bus[0].Mute", if mute { 1. } else { 0. }) {
                change.mute = None;
                rejected = true;
            }
        }
        if let Some(value) = change.spotify {
            if Some(value) == self.spotify_volume {
                change.spotify = None;
            } else if !remote.set("Strip[2].Gain", model::percent_to_gain(value)) {
                change.spotify = None;
                rejected = true;
            }
        }
        if rejected {
            self.status = "Banana rejected the A1 change".into();
            self.invalidate(FOOTER);
        }
        if !change.empty() {
            self.audio_flight = Some((change, Instant::now()));
            unsafe {
                if !self.window.is_null() {
                    SetTimer(self.window, VOLUME_TIMER, 35, None);
                }
            }
        }
    }
    fn primary_boost(&self) -> bool {
        self.connected
            && self.boost_switch.is_none()
            && self.active == Some(0)
            && self.pending.is_none()
            && self.settings.devices[0]
                .as_ref()
                .is_some_and(|d| Some(&d.id) == self.profile_id.as_ref())
    }
    fn primary_matches_remote(&self, remote: &Remote) -> bool {
        self.primary_boost()
            && self.settings.devices[0]
                .as_ref()
                .is_some_and(|device| remote.output_name().as_deref() == Some(device.name.as_str()))
    }
    fn set_volume(&mut self, percent: u32) {
        if self.connected
            && self.a1_known
            && self.pending.is_none()
            && self.profile_restore.is_none()
            && self.boost_switch.is_none()
        {
            self.audio_queue.volume = Some(percent.min(if self.primary_boost() {
                model::MASTER_BOOST_MAX
            } else {
                100
            }));
            self.flush_audio();
        }
    }
    fn step_volume(&mut self, steps: i32) {
        if !self.connected {
            return;
        }
        if self.audio_flight.is_none() {
            self.read_a1(true);
        }
        let base = self
            .audio_queue
            .volume
            .or_else(|| self.audio_flight.and_then(|(change, _)| change.volume))
            .unwrap_or(self.volume);
        let increment = if base >= 100 && self.primary_boost() {
            1
        } else {
            self.settings.step as i32
        };
        let level =
            (base as i32 + steps * increment).clamp(0, model::MASTER_BOOST_MAX as i32) as u32;
        self.set_volume(if base < 100 { level.min(100) } else { level });
    }
    fn media_key(&mut self, key: u32) {
        match key {
            0xad => self.toggle_mute(),
            0xae => self.step_volume(-1),
            0xaf => self.step_volume(1),
            _ => {}
        }
    }
    fn toggle_mute(&mut self) {
        if !self.connected {
            return;
        }
        if self.audio_flight.is_none() {
            self.read_a1(true);
        }
        if !self.a1_known || self.pending.is_some() || self.profile_restore.is_some() {
            return;
        }
        let base = self
            .audio_queue
            .mute
            .or_else(|| self.audio_flight.and_then(|(change, _)| change.mute))
            .unwrap_or(self.muted);
        self.audio_queue.mute = Some(!base);
        self.flush_audio();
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
            let w = OVERLAY_W * dpi / 96;
            let h = OVERLAY_H * dpi / 96;
            let margin = 20 * dpi / 96;
            let already_visible = IsWindowVisible(self.overlay) != 0;
            self.overlay_start = Some(Instant::now());
            self.overlay_fading_in = !already_visible;
            SetLayeredWindowAttributes(
                self.overlay,
                0,
                if already_visible { 255 } else { 0 },
                LWA_ALPHA,
            );
            SetWindowPos(
                self.overlay,
                HWND_TOPMOST,
                if self.settings.overlay_position % 2 == 0 {
                    work.right - w - margin
                } else {
                    work.left + margin
                },
                if self.settings.overlay_position < 2 {
                    work.bottom - h - margin
                } else {
                    work.top + margin
                },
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
        if self.profile_dirty {
            let _ = self.settings.save();
        }
        unsafe {
            TAKE_MEDIA.store(false, Ordering::Release);
            HOOK_TARGET.store(0, Ordering::Release);
            if !self.hook.is_null() {
                UnhookWindowsHookEx(self.hook);
            }
            self.unregister_hotkeys();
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
#[derive(Default)]
struct GdiCache {
    brushes: HashMap<u32, HBRUSH>,
    pens: HashMap<u32, HPEN>,
    fonts: HashMap<(i32, bool), HFONT>,
}
impl Drop for GdiCache {
    fn drop(&mut self) {
        for handle in self
            .brushes
            .values()
            .chain(self.pens.values())
            .chain(self.fonts.values())
        {
            unsafe {
                DeleteObject(*handle);
            }
        }
    }
}
thread_local! { static GDI: RefCell<GdiCache> = RefCell::new(GdiCache::default()); }
struct Canvas {
    palette: Palette,
    dc: HDC,
    sx: f32,
    sy: f32,
    ox: i32,
    oy: i32,
}
impl Canvas {
    fn rect(&self, x: i32, y: i32, w: i32, h: i32) -> RECT {
        RECT {
            left: self.ox + (x as f32 * self.sx) as i32,
            top: self.oy + (y as f32 * self.sy) as i32,
            right: self.ox + ((x + w) as f32 * self.sx) as i32,
            bottom: self.oy + ((y + h) as f32 * self.sy) as i32,
        }
    }
    fn fill(&self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        unsafe {
            let b = GDI.with(|g| {
                *g.borrow_mut()
                    .brushes
                    .entry(c)
                    .or_insert_with(|| CreateSolidBrush(rgb(c)))
            });
            FillRect(self.dc, &self.rect(x, y, w, h), b);
        }
    }
    fn rounded(&self, x: i32, y: i32, w: i32, h: i32, r: i32, c: u32, border: u32) {
        unsafe {
            let b = GDI.with(|g| {
                *g.borrow_mut()
                    .brushes
                    .entry(c)
                    .or_insert_with(|| CreateSolidBrush(rgb(c)))
            });
            let p = GDI.with(|g| {
                *g.borrow_mut()
                    .pens
                    .entry(border)
                    .or_insert_with(|| CreatePen(PS_SOLID, 1, rgb(border)))
            });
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
        }
    }
    fn text(&self, x: i32, y: i32, w: i32, h: i32, s: &str, size: i32, color: u32, bold: bool) {
        unsafe {
            let pixels = ((size as f32 * self.sy) as i32).max(1);
            let f = GDI.with(|g| {
                let mut g = g.borrow_mut();
                if g.fonts.len() >= 96 && !g.fonts.contains_key(&(pixels, bold)) {
                    for (_, font) in g.fonts.drain() {
                        DeleteObject(font);
                    }
                }
                *g.fonts.entry((pixels, bold)).or_insert_with(|| {
                    CreateFontW(
                        -pixels,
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
                        ANTIALIASED_QUALITY as u32,
                        DEFAULT_PITCH as u32,
                        wide("Segoe UI").as_ptr(),
                    )
                })
            });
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
        }
    }
    fn toggle(&self, x: i32, y: i32, on: bool) {
        let c = if on { self.palette.text } else { 0x424b59 };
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
}
const NAV: Area = Area(630, 19, 110, 38);
const MINIMIZE: Area = Area(751, 19, 39, 38);
const CLOSE: Area = Area(798, 19, 40, 38);
const OUTPUTS: [Area; 2] = [Area(28, 89, 395, 106), Area(437, 89, 395, 106)];
const MUTE: Area = Area(696, 220, 116, 41);
const MIC_MUTE: Area = Area(308, 415, 97, 41);
const MIC_B2: Area = Area(219, 415, 80, 41);
const CABLE_B2: Area = Area(730, 415, 82, 41);
const KEYBINDS: Area = Area(674, 88, 158, 42);
const SETTINGS_LABELS: [&str; 15] = [
    "Primary output",
    "Secondary output",
    "Automatic failover",
    "Restore preferred output",
    "Capture media keys",
    "Volume increment",
    "Microphone input",
    "Noise gate preset",
    "Start Banana automatically",
    "Start Spotify after Banana",
    "Early startup",
    "Overlay position",
    "Default master volume",
    "Default Spotify volume",
    "Fixed electric blue",
];
fn setting_row(i: usize) -> Area {
    Area(
        28 + (i % 2) as i32 * 409,
        138 + (i / 2) as i32 * 55,
        395,
        47,
    )
}
fn binding_row(i: usize) -> Area {
    Area(320, 139 + i as i32 * 61, 360, 46)
}
fn clear_row(i: usize) -> Area {
    Area(695, 139 + i as i32 * 61, 137, 46)
}

fn binding_text(binding: Binding) -> String {
    let mut label = String::new();
    for (mask, name) in [(2, "Ctrl"), (1, "Alt"), (4, "Shift"), (8, "Win")] {
        if binding.modifiers & mask != 0 {
            label.push_str(name);
            label.push_str(" + ");
        }
    }
    let key = binding.key;
    let name = match key {
        0x30..=0x39 | 0x41..=0x5a => char::from_u32(key).unwrap().to_string(),
        0x60..=0x69 => format!("Numpad {}", key - 0x60),
        0x6a => "Numpad *".into(),
        0x6b => "Numpad +".into(),
        0x6d => "Numpad −".into(),
        0x6e => "Numpad .".into(),
        0x6f => "Numpad /".into(),
        0x70..=0x87 => format!("F{}", key - 0x6f),
        _ => {
            let scan = unsafe { MapVirtualKeyW(key, MAPVK_VK_TO_VSC_EX) };
            let mut buffer = [0u16; 64];
            let extended = u32::from(scan & 0xff00 != 0) << 24;
            let count = unsafe {
                GetKeyNameTextW(
                    (((scan & 0xff) << 16) | extended) as i32,
                    buffer.as_mut_ptr(),
                    buffer.len() as i32,
                )
            };
            if count > 0 {
                String::from_utf16_lossy(&buffer[..count as usize])
            } else {
                format!("Key {key:#04x}")
            }
        }
    };
    label.push_str(&name);
    label
}

impl App {
    fn invalidate(&self, area: Area) {
        unsafe {
            if IsWindowVisible(self.window) == 0 || IsIconic(self.window) != 0 {
                return;
            }
            let mut r: RECT = std::mem::zeroed();
            GetClientRect(self.window, &mut r);
            let Area(x, y, w, h) = area;
            let (scale, ox, oy) = viewport(r.right, r.bottom);
            let rect = RECT {
                left: ox + (x as f32 * scale).floor() as i32,
                top: oy + (y as f32 * scale).floor() as i32,
                right: ox + ((x + w) as f32 * scale).ceil() as i32,
                bottom: oy + ((y + h) as f32 * scale).ceil() as i32,
            };
            InvalidateRect(self.window, &rect, 0);
        }
    }
    fn hit(&self, x: i32, y: i32) -> Option<Area> {
        let mut areas = [NAV, MINIMIZE, CLOSE].into_iter();
        let header = areas.find(|a| a.contains(x, y));
        header.or_else(|| {
            if !self.settings_page {
                [
                    OUTPUTS[0],
                    OUTPUTS[1],
                    MUTE,
                    MIC_MUTE,
                    MIC_B2,
                    CABLE_B2,
                    WAVE,
                    SPOTIFY_WAVE,
                ]
                .into_iter()
                .find(|a| {
                    a.contains(x, y) && ((*a != WAVE && *a != SPOTIFY_WAVE) || self.connected)
                })
            } else if self.keybinds_page {
                (0..5)
                    .flat_map(|i| [binding_row(i), clear_row(i)])
                    .find(|a| a.contains(x, y))
            } else {
                std::iter::once(KEYBINDS)
                    .chain((0..SETTINGS_LABELS.len()).map(setting_row))
                    .find(|a| a.contains(x, y))
            }
        })
    }
    fn point(&mut self, x: i32, y: i32) {
        let hit = self.hit(x, y);
        if hit != self.hovered {
            if let Some(old) = self.hovered {
                self.invalidate(old);
            }
            self.hovered = hit;
            if let Some(new) = hit {
                self.invalidate(new);
            }
        }
        let wave = self
            .dragging
            .or(hit.filter(|area| *area == WAVE || *area == SPOTIFY_WAVE));
        let cursor = wave.map(|area| x.clamp(area.0, area.0 + area.2 - 1));
        if self.cursor_wave != cursor {
            self.cursor_wave = cursor;
            self.invalidate(WAVE);
            self.invalidate(SPOTIFY_WAVE);
        }
    }
    fn leave(&mut self) {
        if let Some(area) = self.hovered.take() {
            self.invalidate(area);
        }
        self.cursor_wave = None;
        self.invalidate(WAVE);
        self.invalidate(SPOTIFY_WAVE);
    }
    fn cancel_recording(&mut self) {
        if self.recording.take().is_some() {
            self.register_hotkeys();
        }
    }
    fn toggle_visibility(&mut self) {
        unsafe {
            if IsWindowVisible(self.window) != 0 && IsIconic(self.window) == 0 {
                ShowWindow(self.window, SW_HIDE);
            } else {
                ShowWindow(self.window, SW_RESTORE);
                SetForegroundWindow(self.window);
            }
        }
    }
    fn click(&mut self, x: i32, y: i32) {
        let Some(area) = self.hit(x, y) else { return };
        if area == WAVE || area == SPOTIFY_WAVE {
            self.dragging = Some(area);
            unsafe {
                SetCapture(self.window);
            }
            self.point(x, y);
            self.slider(x);
            return;
        }
        self.pressed = Some(area);
        self.release_start = None;
        unsafe {
            KillTimer(self.window, RELEASE_TIMER);
        }
        self.invalidate(area);
        unsafe {
            SetCapture(self.window);
        }
    }
    fn click_action(&mut self, area: Area, x: i32) {
        if area == CLOSE {
            unsafe {
                PostMessageW(self.window, WM_CLOSE, 0, 0);
            }
        } else if area == MINIMIZE {
            unsafe {
                ShowWindow(self.window, SW_MINIMIZE);
            }
        } else if area == NAV {
            self.cancel_recording();
            if self.keybinds_page {
                self.keybinds_page = false;
            } else if self.settings_page {
                self.settings_page = false;
            } else {
                self.open_settings();
            }
            self.repaint();
        } else if self.keybinds_page {
            for i in 0..5 {
                if area == binding_row(i) {
                    self.unregister_hotkeys();
                    self.recording = Some(i);
                    self.repaint();
                    break;
                }
                if area == clear_row(i) {
                    self.recording = None;
                    self.settings.bindings[i] = None;
                    self.register_hotkeys();
                    self.save();
                    self.repaint();
                    break;
                }
            }
        } else if self.settings_page {
            if area == KEYBINDS {
                self.keybinds_page = true;
                self.repaint();
                return;
            }
            let Some(i) = (0..SETTINGS_LABELS.len()).find(|i| area == setting_row(*i)) else {
                return;
            };
            match i {
                0 | 1 => self.device_menu(i),
                2 => {
                    self.settings.auto = !self.settings.auto;
                    self.save();
                    self.refresh_devices();
                }
                3 => {
                    self.settings.restore = !self.settings.restore;
                    self.save();
                    self.refresh_devices();
                }
                4 => {
                    self.settings.media = !self.settings.media;
                    self.set_media();
                    self.save();
                }
                5 => {
                    self.settings.step = self.settings.step % 10 + 1;
                    self.save();
                }
                6 => {
                    self.settings.mic_strip = (self.settings.mic_strip + 1) % 3;
                    self.mic_b2 = None;
                    self.settings.gate = None;
                    self.save();
                    self.read_parameters();
                }
                7 => {
                    if x >= 707 {
                        self.gate_adjust(if x >= 769 { 0.5 } else { -0.5 });
                    }
                }
                8 => {
                    self.settings.launch = !self.settings.launch;
                    self.save();
                }
                9 => {
                    self.settings.spotify = !self.settings.spotify;
                    self.save();
                }
                10 => {
                    if let Some(enabled) = self.early_startup {
                        self.update_startup(if enabled { "disable" } else { "enable" });
                    } else {
                        self.update_startup("status");
                    }
                }
                11 => {
                    self.settings.overlay_position = (self.settings.overlay_position + 1) % 4;
                    self.save();
                }
                12 | 13 => {
                    let volume = &mut self.settings.defaults[i - 12];
                    if x >= area.0 + 282 {
                        *volume = if x >= area.0 + 335 {
                            (*volume + 5).min(100)
                        } else {
                            volume.saturating_sub(5)
                        };
                        self.save();
                    }
                }
                14 => {
                    self.settings.fixed_blue = !self.settings.fixed_blue;
                    self.refresh_palette();
                    self.save();
                }
                _ => {}
            }
            self.invalidate(area);
        } else {
            if let Some(i) = OUTPUTS.iter().position(|output| *output == area) {
                if self.settings.devices[i].is_some() {
                    self.switch(i, true);
                } else {
                    self.open_settings();
                    self.repaint();
                }
            } else if area == MUTE {
                self.toggle_mute();
            } else if area == MIC_MUTE {
                self.toggle_mic();
            } else if area == MIC_B2 {
                self.toggle_b2(self.settings.mic_strip);
            } else if area == CABLE_B2 {
                self.toggle_b2(CABLE_STRIP);
            }
        }
    }
    fn slider(&mut self, x: i32) {
        let area = self.dragging.unwrap_or(WAVE);
        let percent = model::waveform_percent(x, area.0, area.2);
        if area == WAVE {
            self.set_volume(model::master_from_waveform(percent, self.primary_boost()));
        } else if self.connected
            && self.spotify_volume.is_some()
            && self.pending.is_none()
            && self.profile_restore.is_none()
        {
            self.audio_queue.spotify = Some(percent);
            self.flush_audio();
        }
    }
}

fn mix(a: u32, b: u32, count: u32, total: u32) -> u32 {
    let channel = |shift: u32| {
        ((((a >> shift) & 255) * (total - count) + ((b >> shift) & 255) * count) / total) << shift
    };
    channel(16) | channel(8) | channel(0)
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Palette {
    text: u32,
    base: u32,
    bands: [u32; 16],
}
impl Palette {
    fn current(fixed: bool) -> Self {
        let mut argb = 0;
        let mut opaque = 0;
        let system = !fixed && unsafe { DwmGetColorizationColor(&mut argb, &mut opaque) } >= 0;
        let base = if system { argb & 0xffffff } else { 0x2362f3 };
        let text = if system {
            mix(base, 0xffffff, 3, 5)
        } else {
            BLUE
        };
        let dark = if system {
            mix(base, 0xffffff, 2, 5)
        } else {
            base
        };
        let light = if system {
            mix(base, 0xffffff, 2, 3)
        } else {
            0x47c5ff
        };
        Self {
            text,
            base,
            bands: std::array::from_fn(|i| mix(dark, light, i as u32, 15)),
        }
    }
}
impl App {
    fn refresh_palette(&mut self) {
        let palette = Palette::current(self.settings.fixed_blue);
        if palette != self.palette {
            self.palette = palette;
            GDI.with(|cache| {
                let mut cache = cache.borrow_mut();
                let mut old = std::mem::take(&mut *cache);
                std::mem::swap(&mut cache.fonts, &mut old.fonts);
            });
            self.repaint();
            unsafe {
                if IsWindowVisible(self.overlay) != 0 {
                    InvalidateRect(self.overlay, null(), 0);
                }
            }
        }
    }
}
impl Canvas {
    fn panel(&self, app: &App, area: Area, active: bool, enabled: bool) {
        let Area(x, y, w, h) = area;
        let hover = enabled && app.hovered == Some(area);
        let phase = if enabled && app.pressed == Some(area) {
            app.release_start.map_or(6, |start| {
                6u32.saturating_sub((start.elapsed().as_millis() / 17) as u32)
            })
        } else {
            0
        };
        let inset = (phase / 3) as i32;
        let face = if active {
            mix(CARD, self.palette.base, 1, 4)
        } else if hover {
            0x232d3e
        } else {
            CARD
        };
        let edge = if hover || active {
            mix(BORDER, self.palette.text, 1, 2)
        } else {
            BORDER
        };
        self.rounded(
            x + inset,
            y + inset,
            w - 2 * inset,
            h - 2 * inset,
            14,
            mix(face, mix(CARD, self.palette.base, 1, 3), phase, 6),
            mix(edge, self.palette.text, phase, 6),
        );
        if active {
            let width = w - 26;
            for (i, color) in self.palette.bands.into_iter().enumerate() {
                let start = i as i32 * width / 16;
                let end = (i as i32 + 1) * width / 16;
                self.fill(x + 13 + start, y + h - 6 - inset, end - start, 2, color);
            }
        }
    }
    fn action(&self, app: &App, area: Area, title: &str, active: bool, enabled: bool) {
        self.panel(app, area, active, enabled);
        let Area(x, y, w, h) = area;
        self.text(
            x + 12,
            y,
            w - 19,
            h,
            title,
            15,
            if !enabled {
                SUB
            } else if active {
                self.palette.text
            } else {
                FG
            },
            true,
        );
    }
    fn master_waveform(
        &self,
        area: Area,
        level: u32,
        muted: bool,
        cursor: Option<i32>,
        boost: bool,
    ) {
        self.draw_waveform(
            area,
            model::master_waveform_fill(level, boost),
            muted,
            cursor,
            boost,
        );
    }
    fn waveform(&self, area: Area, volume: u32, muted: bool, cursor: Option<i32>) {
        self.draw_waveform(area, volume, muted, cursor, false);
    }
    fn draw_waveform(
        &self,
        area: Area,
        volume: u32,
        muted: bool,
        cursor: Option<i32>,
        boost: bool,
    ) {
        const BARS: usize = 96;
        const HEIGHTS: [i32; BARS] = wave_heights();
        let Area(x, y, w, h) = area;
        let cursor = cursor.map(|value| value - x);
        for (i, height) in HEIGHTS.into_iter().enumerate() {
            let left = i as i32 * w / BARS as i32;
            let right = (i as i32 + 1) * w / BARS as i32;
            let width = (right - left - 2).max(1);
            let bar = (height * h / 100).max(2);
            let top = y + (h - bar) / 2;
            let band = i as u32 * 15 / (BARS - 1) as u32;
            let inactive = if muted { 0x273141 } else { 0x28384e };
            let lit = !muted && (left + 1) * 100 < volume as i32 * w;
            let hover = cursor.is_some_and(|p| (left - p).abs() <= w / 30);
            let red_zone = boost && left * 100 >= model::BOOST_START as i32 * w;
            let color = if red_zone {
                if lit {
                    0xff5368
                } else {
                    0x50272f
                }
            } else if lit {
                self.palette.bands[band as usize]
            } else {
                inactive
            };
            if lit {
                self.fill(
                    x + left - 1,
                    top - 1,
                    width + 2,
                    bar + 2,
                    mix(CARD, self.palette.base, 1, 4),
                );
            }
            self.fill(
                x + left,
                top,
                width,
                bar,
                if hover {
                    mix(color, 0xc1e6ff, 1, 3)
                } else {
                    color
                },
            );
            if lit && bar >= 8 {
                self.fill(x + left, top, width, 2, mix(color, 0xe0f4ff, 1, 3));
            }
        }
    }
}

const fn wave_heights() -> [i32; 96] {
    let envelopes = [18, 50, 28, 82, 38, 100, 22, 68, 40, 92, 33, 63, 20];
    let mut heights = [0; 96];
    let mut i = 0;
    let mut seed = 5753u32;
    while i < heights.len() {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let segment = i / 8;
        let ratio = (i % 8) as i32;
        let envelope = (envelopes[segment] * (8 - ratio) + envelopes[segment + 1] * ratio) / 8;
        heights[i] = 8 + envelope * (45 + ((seed >> 22) % 56) as i32) / 100;
        i += 1;
    }
    heights
}

fn draw_main(c: &Canvas, a: &App) {
    c.fill(0, 0, W, H, BG);
    c.rounded(
        28,
        20,
        34,
        34,
        13,
        mix(CARD, c.palette.base, 1, 4),
        mix(BORDER, c.palette.text, 1, 2),
    );
    c.fill(37, 35, 3, 6, c.palette.text);
    c.fill(43, 29, 3, 18, c.palette.text);
    c.fill(49, 33, 3, 10, c.palette.text);
    c.text(
        76,
        16,
        500,
        44,
        if a.keybinds_page {
            "Keybinds"
        } else if a.settings_page {
            "Settings"
        } else {
            "Knob"
        },
        28,
        FG,
        true,
    );
    c.action(
        a,
        NAV,
        if a.settings_page { "Back" } else { "Settings" },
        false,
        true,
    );
    c.action(a, MINIMIZE, "–", false, true);
    c.action(a, CLOSE, "×", false, true);
    c.fill(28, 72, 804, 1, BORDER);
    if a.keybinds_page {
        c.text(
            30,
            85,
            802,
            42,
            "Single keys may interrupt typing or gaming. Press Esc to cancel recording.",
            14,
            SUB,
            false,
        );
        for (i, title) in BIND_NAMES.iter().enumerate() {
            let Area(_, y, _, _) = binding_row(i);
            c.text(30, y, 280, 46, title, 18, FG, true);
            let binding = a.settings.bindings[i];
            let label = if a.recording == Some(i) {
                "Press shortcut…".into()
            } else if let Some(b) = binding {
                let label = binding_text(b);
                if b.modifiers == 0 {
                    format!("{label}  ·  Global single key")
                } else if !a.hotkeys_ok[i] && a.recording.is_none() {
                    format!("{label}  ·  Unavailable")
                } else {
                    label
                }
            } else {
                "Record shortcut".into()
            };
            c.action(a, binding_row(i), &label, a.recording == Some(i), true);
            c.action(a, clear_row(i), "Clear", false, binding.is_some());
        }
    } else if a.settings_page {
        c.text(30, 88, 460, 42, "Audio and startup", 20, FG, true);
        c.action(a, KEYBINDS, "Keybinds", false, true);
        for (i, label) in SETTINGS_LABELS.iter().enumerate() {
            let area = setting_row(i);
            let Area(x, y, _, h) = area;
            c.panel(a, area, false, true);
            if i < 2 {
                c.text(x + 13, y + 2, 370, 18, label, 12, SUB, true);
                let name = a.settings.devices[i]
                    .as_ref()
                    .map_or("Choose device…", |d| d.name.as_str());
                c.text(x + 13, y + 19, 369, 24, name, 14, c.palette.text, true);
                continue;
            }
            c.text(
                x + 13,
                y,
                if matches!(i, 2 | 3 | 4 | 8 | 9 | 10 | 14) {
                    310
                } else {
                    185
                },
                h,
                label,
                14,
                FG,
                true,
            );
            let state = match i {
                2 => Some(a.settings.auto),
                3 => Some(a.settings.restore),
                4 => Some(a.settings.media),
                8 => Some(a.settings.launch),
                9 => Some(a.settings.spotify),
                10 => a.early_startup,
                14 => Some(a.settings.fixed_blue),
                _ => None,
            };
            if a.startup_job.is_some() && i == 10 {
                c.text(x + 202, y, 180, h, "Checking…", 13, SUB, false);
            } else if let Some(on) = state {
                c.toggle(x + 335, y + 13, on);
            } else if matches!(i, 12 | 13) {
                c.text(
                    x + 202,
                    y,
                    70,
                    h,
                    &format!("{}%", a.settings.defaults[i - 12]),
                    14,
                    c.palette.text,
                    true,
                );
                c.text(x + 294, y, 39, h, "−", 19, FG, true);
                c.text(x + 347, y, 39, h, "+", 19, FG, true);
            } else if i == 7 {
                c.text(
                    x + 203,
                    y,
                    64,
                    h,
                    &format!("{:.1}", a.gate),
                    14,
                    c.palette.text,
                    true,
                );
                c.text(x + 277, y, 100, h, "−        +", 18, FG, true);
            } else {
                let value = match i {
                    0 | 1 => a.settings.devices[i]
                        .as_ref()
                        .map_or("Choose device…".into(), |d| d.name.clone()),
                    5 => format!("{}%", a.settings.step),
                    6 => format!("Hardware input {}", a.settings.mic_strip + 1),
                    10 => "Refresh task status".into(),
                    11 => ["Bottom right", "Bottom left", "Top right", "Top left"]
                        [a.settings.overlay_position as usize]
                        .into(),
                    _ => String::new(),
                };
                c.text(x + 202, y, 180, h, &value, 14, c.palette.text, true);
            }
        }
    } else {
        for (i, area) in OUTPUTS.into_iter().enumerate() {
            let Area(x, y, _, _) = area;
            let active = a.active == Some(i) && a.available[i];
            let saved = a.settings.devices[i].as_ref();
            let switching = a.pending.is_some_and(|(target, _)| target == i);
            let (state, color) = if switching {
                ("Switching…", c.palette.text)
            } else if active {
                ("●  Active", GREEN)
            } else if a.available[i] {
                ("●  Standby", c.palette.text)
            } else if saved.is_some() {
                ("○  Disconnected", RED)
            } else {
                ("Configure in Settings", SUB)
            };
            c.panel(a, area, active, a.available[i] || saved.is_none());
            c.text(
                x + 18,
                y + 9,
                350,
                22,
                ["Primary output", "Secondary output"][i],
                13,
                SUB,
                true,
            );
            c.text(
                x + 18,
                y + 32,
                355,
                36,
                saved.map_or("Choose output", |d| d.name.as_str()),
                22,
                FG,
                true,
            );
            c.text(x + 18, y + 71, 355, 22, state, 13, color, true);
        }
        c.rounded(28, 207, 804, 178, 16, CARD, BORDER);
        c.text(48, 217, 360, 34, "Master volume", 22, FG, true);
        c.text(
            48,
            250,
            360,
            20,
            if a.muted {
                "Voicemeeter A1  ·  Muted"
            } else {
                "Voicemeeter A1"
            },
            13,
            SUB,
            false,
        );
        let level = a
            .profile_restore
            .map(|pair| pair[0])
            .or(a.a1_known.then_some(a.volume));
        let percent = level.map_or("—".into(), master_label);
        c.text(
            568,
            213,
            120,
            54,
            &percent,
            37,
            if a.muted {
                SUB
            } else if level.is_some_and(|v| v > 100) {
                RED
            } else {
                c.palette.text
            },
            true,
        );
        c.action(
            a,
            MUTE,
            if a.muted { "Unmute" } else { "Mute" },
            a.muted,
            a.connected && a.a1_known,
        );
        c.master_waveform(
            WAVE,
            a.profile_restore
                .map_or(if a.a1_known { a.volume } else { 0 }, |pair| pair[0]),
            a.muted,
            a.cursor_wave
                .filter(|_| a.dragging.or(a.hovered) == Some(WAVE)),
            a.primary_boost(),
        );
        c.rounded(28, 397, 395, 182, 16, CARD, BORDER);
        c.rounded(437, 397, 395, 182, 16, CARD, BORDER);
        c.text(46, 403, 167, 30, "Microphone", 19, FG, true);
        c.text(
            46,
            433,
            170,
            25,
            &format!("Input {}  ·  Gate {:.1}", a.settings.mic_strip + 1, a.gate),
            13,
            SUB,
            false,
        );
        c.action(a, MIC_B2, "B2", a.mic_b2 == Some(true), a.mic_b2.is_some());
        c.action(
            a,
            MIC_MUTE,
            if a.mic_muted { "Unmute" } else { "Mute" },
            a.mic_muted,
            a.connected,
        );
        c.text(455, 403, 240, 30, "Spotify", 19, FG, true);
        c.text(
            455,
            433,
            255,
            25,
            "VB-CABLE · Hardware input 3",
            13,
            SUB,
            false,
        );
        let spotify = a.profile_restore.map(|pair| pair[1]).or(a.spotify_volume);
        c.text(
            650,
            414,
            74,
            42,
            &spotify.map_or("—".into(), |value| format!("{value}%")),
            24,
            c.palette.text,
            true,
        );
        c.waveform(
            SPOTIFY_WAVE,
            spotify.unwrap_or(0),
            false,
            a.cursor_wave
                .filter(|_| a.dragging.or(a.hovered) == Some(SPOTIFY_WAVE)),
        );
        c.action(
            a,
            CABLE_B2,
            "B2",
            a.cable_b2 == Some(true),
            a.cable_b2.is_some(),
        );
    }
    c.rounded(
        30,
        604,
        8,
        8,
        8,
        if a.connected { GREEN } else { RED },
        if a.connected { GREEN } else { RED },
    );
    c.text(48, 593, 782, 28, &a.status, 12, SUB, false);
}

fn master_label(level: u32) -> String {
    if level > 100 {
        format!("+{} dB", level - 100)
    } else {
        format!("{level}%")
    }
}
fn draw_overlay(c: &Canvas, a: &App) {
    c.fill(0, 0, OVERLAY_W, OVERLAY_H, BG);
    c.rounded(
        0,
        0,
        OVERLAY_W,
        OVERLAY_H,
        19,
        0x151d2a,
        mix(BORDER, c.palette.text, 1, 3),
    );
    c.text(
        17,
        10,
        27,
        32,
        if a.muted { "⊘" } else { "◖))" },
        17,
        c.palette.text,
        true,
    );
    c.text(
        51,
        9,
        174,
        34,
        if a.muted { "Muted" } else { &a.overlay_label },
        15,
        FG,
        true,
    );
    c.text(
        216,
        5,
        110,
        44,
        &master_label(a.volume),
        26,
        if a.muted {
            SUB
        } else if a.volume > 100 {
            RED
        } else {
            c.palette.text
        },
        true,
    );
    c.master_waveform(
        Area(18, 47, 300, 48),
        a.volume,
        a.muted,
        None,
        a.primary_boost(),
    );
}

struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    prior: HGDIOBJ,
    size: (i32, i32),
}
impl Surface {
    unsafe fn create(dc: HDC, w: i32, h: i32) -> Option<Self> {
        let mem = CreateCompatibleDC(dc);
        if mem.is_null() {
            return None;
        }
        let bitmap = CreateCompatibleBitmap(dc, w, h);
        if bitmap.is_null() {
            DeleteDC(mem);
            return None;
        }
        let prior = SelectObject(mem, bitmap);
        Some(Self {
            dc: mem,
            bitmap,
            prior,
            size: (w, h),
        })
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.prior);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}
thread_local! {
    static SURFACES: RefCell<[Option<Surface>;2]> = const { RefCell::new([None,None]) };
}
fn viewport(width: i32, height: i32) -> (f32, i32, i32) {
    let scale = (width as f32 / W as f32)
        .min(height as f32 / H as f32)
        .max(0.001);
    (
        scale,
        ((width as f32 - W as f32 * scale) / 2.) as i32,
        ((height as f32 - H as f32 * scale) / 2.) as i32,
    )
}
unsafe fn paint(window: HWND, a: Option<&App>, overlay: bool) {
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let dc = BeginPaint(window, &mut ps);
    if !dc.is_null() && IsWindowVisible(window) != 0 && IsIconic(window) == 0 {
        let mut r: RECT = std::mem::zeroed();
        GetClientRect(window, &mut r);
        let w = r.right.max(1);
        let h = r.bottom.max(1);
        SURFACES.with(|buffers| {
            let mut buffers = buffers.borrow_mut();
            let buffer = &mut buffers[usize::from(overlay)];
            let fresh = buffer.as_ref().is_none_or(|s| s.size != (w, h));
            if fresh {
                *buffer = Surface::create(dc, w, h);
            }
            let draw_dc = buffer.as_ref().map_or(dc, |surface| surface.dc);
            let (sx, sy, ox, oy) = if overlay {
                (
                    w as f32 / OVERLAY_W as f32,
                    h as f32 / OVERLAY_H as f32,
                    0,
                    0,
                )
            } else {
                let (scale, ox, oy) = viewport(w, h);
                (scale, scale, ox, oy)
            };
            let c = Canvas {
                palette: a.map_or_else(|| Palette::current(true), |app| app.palette),
                dc: draw_dc,
                sx,
                sy,
                ox,
                oy,
            };
            let dirty = ps.rcPaint;
            if let Some(a) = a {
                if !fresh {
                    IntersectClipRect(draw_dc, dirty.left, dirty.top, dirty.right, dirty.bottom);
                }
                if overlay {
                    draw_overlay(&c, a);
                } else {
                    let wave = c.rect(WAVE.0, WAVE.1, WAVE.2, WAVE.3);
                    if !fresh
                        && !a.settings_page
                        && dirty.left >= wave.left
                        && dirty.top >= wave.top
                        && dirty.right <= wave.right + 1
                        && dirty.bottom <= wave.bottom + 1
                    {
                        c.fill(WAVE.0, WAVE.1, WAVE.2, WAVE.3, CARD);
                        c.master_waveform(
                            WAVE,
                            a.profile_restore
                                .map_or(if a.a1_known { a.volume } else { 0 }, |pair| pair[0]),
                            a.muted,
                            a.cursor_wave
                                .filter(|_| a.dragging.or(a.hovered) == Some(WAVE)),
                            a.primary_boost(),
                        );
                    } else {
                        let brush = GDI.with(|g| {
                            *g.borrow_mut()
                                .brushes
                                .entry(BG)
                                .or_insert_with(|| CreateSolidBrush(rgb(BG)))
                        });
                        FillRect(draw_dc, &r, brush);
                        draw_main(&c, a);
                    }
                }
                if !fresh {
                    SelectClipRgn(draw_dc, null_mut());
                }
            } else if fresh {
                c.fill(0, 0, W, H, BG);
            }
            if let Some(surface) = buffer {
                BitBlt(
                    dc,
                    dirty.left,
                    dirty.top,
                    dirty.right - dirty.left,
                    dirty.bottom - dirty.top,
                    surface.dc,
                    dirty.left,
                    dirty.top,
                    SRCCOPY,
                );
            }
        });
    }
    EndPaint(window, &ps);
}
fn screen_point(l: LPARAM) -> POINT {
    POINT {
        x: (l as u16 as i16) as i32,
        y: ((l >> 16) as u16 as i16) as i32,
    }
}
unsafe fn logical_point(window: HWND, point: POINT) -> (i32, i32) {
    let mut r: RECT = std::mem::zeroed();
    GetClientRect(window, &mut r);
    let (scale, ox, oy) = viewport(r.right, r.bottom);
    (
        ((point.x - ox) as f32 / scale).floor() as i32,
        ((point.y - oy) as f32 / scale).floor() as i32,
    )
}
unsafe fn coords(window: HWND, l: LPARAM) -> (i32, i32) {
    logical_point(window, screen_point(l))
}
unsafe extern "system" fn wndproc(window: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_ERASEBKGND {
        return 1;
    }
    if (msg == WM_SHOWWINDOW && w == 0) || (msg == WM_SIZE && w == SIZE_MINIMIZED as usize) {
        SURFACES.with(|s| s.borrow_mut()[0].take());
    }
    if msg == WM_GETMINMAXINFO {
        let info = &mut *(l as *mut MINMAXINFO);
        let dpi = GetDpiForWindow(window).max(96) as i32;
        info.ptMinTrackSize.x = 610 * dpi / 96;
        info.ptMinTrackSize.y = 365 * dpi / 96;
        return 0;
    }
    if msg == WM_NCCALCSIZE {
        if w != 0 && IsZoomed(window) != 0 {
            let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
            let mut info: MONITORINFO = std::mem::zeroed();
            info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(monitor, &mut info) != 0 {
                (*(l as *mut NCCALCSIZE_PARAMS)).rgrc[0] = info.rcWork;
            }
        }
        return 0;
    }
    if msg == WM_NCHITTEST {
        let mut point = screen_point(l);
        ScreenToClient(window, &mut point);
        let mut client: RECT = std::mem::zeroed();
        GetClientRect(window, &mut client);
        let border = (5 * GetDpiForWindow(window) as i32 / 96).max(4);
        if IsZoomed(window) == 0 {
            let left = point.x < border;
            let right = point.x >= client.right - border;
            let top = point.y < border;
            let bottom = point.y >= client.bottom - border;
            match (left, right, top, bottom) {
                (true, _, true, _) => return HTTOPLEFT as isize,
                (_, true, true, _) => return HTTOPRIGHT as isize,
                (true, _, _, true) => return HTBOTTOMLEFT as isize,
                (_, true, _, true) => return HTBOTTOMRIGHT as isize,
                (true, _, _, _) => return HTLEFT as isize,
                (_, true, _, _) => return HTRIGHT as isize,
                (_, _, true, _) => return HTTOP as isize,
                (_, _, _, true) => return HTBOTTOM as isize,
                _ => {}
            }
        }
        let (x, y) = logical_point(window, point);
        return if y < 72 && ![NAV, MINIMIZE, CLOSE].iter().any(|a| a.contains(x, y)) {
            HTCAPTION
        } else {
            HTCLIENT
        } as isize;
    }
    if msg == WM_DESTROY {
        PostQuitMessage(0);
        return 0;
    }
    if msg == WM_DPICHANGED {
        GDI.with(|g| {
            g.borrow_mut().fonts.drain().for_each(|(_, f)| {
                DeleteObject(f);
            })
        });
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
                PROFILE_SAVE => {
                    KillTimer(window, PROFILE_SAVE);
                    if a.profile_dirty {
                        a.save();
                        a.invalidate(FOOTER);
                    }
                }
                VOLUME_TIMER => a.audio_tick(),
                RELEASE_TIMER => {
                    if let Some(area) = a.pressed {
                        a.invalidate(area);
                    }
                    if a.release_start
                        .is_none_or(|start| start.elapsed() >= Duration::from_millis(102))
                    {
                        a.pressed = None;
                        a.release_start = None;
                        KillTimer(window, RELEASE_TIMER);
                    }
                }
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
                        if elapsed >= 1500 {
                            KillTimer(window, OVERLAY_TIMER);
                            ShowWindow(a.overlay, SW_HIDE);
                            a.overlay_start = None;
                        } else if a.overlay_fading_in && elapsed < 110 {
                            SetLayeredWindowAttributes(
                                a.overlay,
                                0,
                                (elapsed * 255 / 110) as u8,
                                LWA_ALPHA,
                            );
                        } else if elapsed < 1360 {
                            SetLayeredWindowAttributes(a.overlay, 0, 255, LWA_ALPHA);
                            SetTimer(window, OVERLAY_TIMER, (1360 - elapsed).max(1) as u32, None);
                        } else {
                            SetLayeredWindowAttributes(
                                a.overlay,
                                0,
                                ((1500 - elapsed) * 255 / 140) as u8,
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
            WM_DWMCOLORIZATIONCOLORCHANGED | WM_THEMECHANGED | WM_SETTINGCHANGE => {
                a.refresh_palette()
            }
            STARTUP_RESULT => a.startup_result(),
            WM_HOTKEY if a.recording.is_none() => match w as i32 - HOTKEY_ID {
                0 => a.step_volume(1),
                1 => a.step_volume(-1),
                2 => a.toggle_mute(),
                3 => a.toggle_visibility(),
                4 => a.toggle_output(),
                _ => {}
            },
            WM_LBUTTONDOWN => {
                let (x, y) = coords(window, l);
                a.click(x, y);
            }
            WM_MOUSEMOVE => {
                let (x, y) = coords(window, l);
                if !a.tracking_mouse {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: window,
                        dwHoverTime: 0,
                    };
                    a.tracking_mouse = TrackMouseEvent(&mut track) != 0;
                }
                a.point(x, y);
                if a.dragging.is_some() {
                    a.slider(x);
                }
            }
            WM_MOUSELEAVE => {
                a.tracking_mouse = false;
                if a.dragging.is_none() {
                    a.leave();
                }
            }
            WM_LBUTTONUP => {
                let (x, y) = coords(window, l);
                if a.dragging.is_some() {
                    a.slider(x);
                    a.dragging = None;
                    a.point(x, y);
                    ReleaseCapture();
                } else if let Some(area) = a.pressed.filter(|_| a.release_start.is_none()) {
                    ReleaseCapture();
                    a.release_start = Some(Instant::now());
                    SetTimer(window, RELEASE_TIMER, 16, None);
                    if a.hit(x, y) == Some(area) {
                        a.click_action(area, x);
                    }
                }
            }
            WM_CAPTURECHANGED => {
                a.dragging = None;
                a.leave();
                if let Some(area) = a.pressed.take() {
                    a.invalidate(area);
                }
            }
            WM_MOUSEWHEEL => {
                let mut point = screen_point(l);
                ScreenToClient(window, &mut point);
                let (x, y) = logical_point(window, point);
                if !a.settings_page && WAVE.contains(x, y) {
                    let delta = (w >> 16) as i16 as i32;
                    a.wheel_delta += delta;
                    let steps = a.wheel_delta / 120;
                    a.wheel_delta %= 120;
                    if steps != 0 {
                        a.step_volume(steps);
                    }
                }
            }
            WM_SYSCHAR => {}
            WM_KILLFOCUS => {
                a.cancel_recording();
                a.repaint();
            }
            WM_KEYDOWN | WM_SYSKEYDOWN if a.recording.is_some() => {
                // The Record button itself must not become the binding on key repeat.
                if l & (1 << 30) == 0 {
                    a.finish_binding(w as u32);
                }
            }
            WM_KEYDOWN => match w as u32 {
                0x1b => {
                    if a.keybinds_page {
                        a.keybinds_page = false;
                    } else if a.settings_page {
                        a.settings_page = false;
                    } else if a.tray_ok {
                        ShowWindow(window, SW_HIDE);
                    }
                    a.repaint();
                }
                0x25 if !a.settings_page => a.step_volume(-1),
                0x27 if !a.settings_page => a.step_volume(1),
                0x31 if !a.settings_page => a.switch(0, true),
                0x32 if !a.settings_page => a.switch(1, true),
                0x4d if !a.settings_page && l & (1 << 30) == 0 => a.toggle_mute(),
                0x49 if !a.settings_page && l & (1 << 30) == 0 => a.toggle_mic(),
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
        WM_SHOWWINDOW if w == 0 => {
            SURFACES.with(|s| s.borrow_mut()[1].take());
            DefWindowProcW(window, msg, w, l)
        }
        WM_NCHITTEST => HTTRANSPARENT as isize,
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
        wc.style = CS_HREDRAW | CS_VREDRAW;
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
        let style = WS_OVERLAPPEDWINDOW;
        let rect = RECT {
            left: 0,
            top: 0,
            right: W * dpi as i32 / 96,
            bottom: H * dpi as i32 / 96,
        };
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
        // Let DWM round the custom frame and handle snapped and maximized states.
        DwmSetWindowAttribute(
            window,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&DWMWCP_ROUND as *const i32).cast(),
            std::mem::size_of::<i32>() as u32,
        );
        let no_border = 0xfffffffeu32;
        DwmSetWindowAttribute(
            window,
            DWMWA_BORDER_COLOR as u32,
            (&no_border as *const u32).cast(),
            4,
        );
        let overlay = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT,
            overlay_class.as_ptr(),
            wide("Knob volume").as_ptr(),
            WS_POPUP,
            0,
            0,
            OVERLAY_W,
            OVERLAY_H,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        let mut app = App::new(window, overlay, icon, background, settings, audio);
        HOOK_TARGET.store(window as isize, Ordering::Release);
        app.register_hotkeys();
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::DEFAULT_BINDINGS;

    #[test]
    fn native_default_hotkeys_register() {
        for (i, binding) in DEFAULT_BINDINGS.into_iter().enumerate() {
            let binding = binding.unwrap();
            let id = HOTKEY_ID + i as i32;
            let flags = binding.modifiers | if i >= 2 { MOD_NOREPEAT } else { 0 };
            unsafe {
                assert_ne!(
                    RegisterHotKey(null_mut(), id, flags, binding.key),
                    0,
                    "{}",
                    BIND_NAMES[i]
                );
                assert_ne!(UnregisterHotKey(null_mut(), id), 0);
            }
        }
    }

    #[test]
    fn a1_readback_is_authoritative_and_coalesces_drag() {
        use crate::remote::test_api;
        unsafe {
            let window = CreateWindowExW(
                0,
                wide("STATIC").as_ptr(),
                null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                null_mut(),
                null_mut(),
                null(),
            );
            assert!(!window.is_null());
            let mut app = App::new(
                window,
                null_mut(),
                null_mut(),
                false,
                Settings::default(),
                AudioStartup {
                    remote: Some(test_api::remote()),
                    status: String::new(),
                    launch_at: None,
                },
            );
            app.connected = true;
            test_api::confirm(model::percent_to_gain(60), false);
            app.read_a1(true);
            app.slider(WAVE.0 + WAVE.2 / 2);
            assert_eq!(test_api::sent(), Some((false, model::percent_to_gain(50))));
            assert_eq!(app.volume, 60);
            app.slider(WAVE.0);
            app.slider(WAVE.0 + WAVE.2 - 1);
            assert_eq!(test_api::sent(), Some((false, model::percent_to_gain(50))));
            test_api::confirm(model::percent_to_gain(50), false);
            app.audio_tick();
            assert_eq!(app.volume, 50);
            assert_eq!(test_api::sent(), Some((false, 0.)));
            test_api::confirm(0., false);
            app.audio_tick();
            app.toggle_mute();
            assert_eq!(test_api::sent(), Some((true, 1.)));
            assert!(!app.muted);
            test_api::confirm(0., true);
            app.audio_tick();
            assert!(app.muted);
            test_api::confirm(model::percent_to_gain(35), false);
            app.read_a1(true);
            assert_eq!((app.volume, app.muted), (35, false));
            drop(app);
            DestroyWindow(window);
        }
    }

    #[test]
    fn output_profiles_ignore_stale_gains_during_switch() {
        use crate::remote::test_api;
        let mut settings = Settings::default();
        let devices = [
            Device {
                id: "headphones".into(),
                name: "Headphones".into(),
            },
            Device {
                id: "speakers".into(),
                name: "Speakers".into(),
            },
        ];
        settings.devices = devices.clone().map(Some);
        settings.profiles.insert("headphones".into(), [112, 60]);
        settings.profiles.insert("speakers".into(), [30, 40]);
        let mut app = App::new(
            null_mut(),
            null_mut(),
            null_mut(),
            false,
            settings,
            AudioStartup {
                remote: Some(test_api::remote()),
                status: String::new(),
                launch_at: None,
            },
        );
        app.connected = true;
        app.available = [true; 2];
        app.list = devices.to_vec();
        test_api::confirm(12., false);
        test_api::confirm_output("Headphones", model::percent_to_gain(60));
        app.read_parameters();
        test_api::confirm(10., false);
        app.switch(1, true);
        assert_eq!(app.settings.profiles["headphones"], [110, 60]);
        assert_eq!(test_api::sent(), Some((false, model::percent_to_gain(30))));
        assert!(app.pending.is_none());
        assert!(app.boost_switch.is_some());
        app.audio_tick();
        assert!(app.pending.is_none());
        test_api::confirm(model::percent_to_gain(30), false);
        app.audio_tick();
        assert!(app.boost_switch.is_none());
        assert_eq!(app.pending.map(|(target, _)| target), Some(1));
        test_api::confirm_output("Speakers", model::percent_to_gain(60));
        app.read_parameters();
        assert_eq!(app.profile_restore, Some([30, 40]));
        assert_eq!(test_api::spotify_sent(), Some(model::percent_to_gain(40)));
        app.audio_tick();
        assert_eq!(app.settings.profiles["speakers"], [30, 40]);
        assert_eq!(app.settings.profiles["headphones"], [110, 60]);
        test_api::confirm(model::percent_to_gain(30), false);
        test_api::confirm_output("Speakers", model::percent_to_gain(40));
        app.audio_tick();
        assert!(app.profile_restore.is_none());
        app.profile_dirty = false;
    }

    #[test]
    fn settings_opens_from_cache_with_one_scheduler_job() {
        let mut app = App::new(
            null_mut(),
            null_mut(),
            null_mut(),
            false,
            Settings::default(),
            AudioStartup {
                remote: None,
                status: String::new(),
                launch_at: None,
            },
        );
        app.open_settings();
        assert!(app.settings_page);
        let job = app.startup_job.take().expect("background scheduler query");
        // Leave a receiver in place to prove repeated Settings navigation reuses the current job.
        let (marker, receiver) = mpsc::channel();
        app.startup_job = Some(receiver);
        app.open_settings();
        marker.send(Ok(true)).unwrap();
        assert_eq!(
            app.startup_job.take().unwrap().try_recv().unwrap(),
            Ok(true)
        );
        assert!(job.recv_timeout(Duration::from_secs(15)).unwrap().is_ok());
    }

    #[test]
    fn waveform_entire_rectangle_is_a_hit_target() {
        let Area(x, y, w, h) = WAVE;
        for dx in 0..w {
            assert!(WAVE.contains(x + dx, y));
            assert!(WAVE.contains(x + dx, y + h - 1));
        }
        assert!(!WAVE.contains(x + w, y));
        assert!(!WAVE.contains(x, y + h));
        assert_eq!(model::waveform_percent(x + w - 1, x, w), 100);
    }
}
