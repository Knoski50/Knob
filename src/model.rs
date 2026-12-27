use std::{collections::BTreeMap, fs, path::PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    pub id: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    pub modifiers: u32,
    pub key: u32,
}

impl Binding {
    pub const fn new(modifiers: u32, key: u32) -> Self {
        Self { modifiers, key }
    }
}

pub const DEFAULT_BINDINGS: [Option<Binding>; 5] = [
    Some(Binding::new(1, 0x6b)),
    Some(Binding::new(1, 0x6d)),
    Some(Binding::new(1, 0x60)),
    Some(Binding::new(1, b'K' as u32)),
    Some(Binding::new(3, b'S' as u32)),
];

pub fn waveform_percent(x: i32, left: i32, width: i32) -> u32 {
    ((x - left).clamp(0, width - 1) * 100 + (width - 1) / 2) as u32 / (width - 1) as u32
}

fn parse_binding(value: &str) -> Option<Option<Binding>> {
    if value == "off" {
        return Some(None);
    }
    let (modifiers, key) = value.split_once(',')?;
    let modifiers = modifiers.parse().ok()?;
    let key = key.parse().ok()?;
    (modifiers <= 15 && (1..=254).contains(&key)).then_some(Some(Binding::new(modifiers, key)))
}

#[derive(Clone, Debug)]
pub struct Settings {
    pub devices: [Option<Device>; 2],
    pub auto: bool,
    pub restore: bool,
    pub media: bool,
    pub step: u32,
    pub mic_strip: u32,
    pub gate: Option<f32>,
    pub launch: bool,
    pub spotify: bool,
    pub bindings: [Option<Binding>; 5],
    pub overlay_position: u32,
    pub defaults: [u32; 2],
    pub profiles: BTreeMap<String, [u32; 2]>,
    pub fixed_blue: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            devices: [None, None],
            auto: true,
            restore: true,
            media: true,
            step: 2,
            mic_strip: 0,
            gate: None,
            launch: true,
            spotify: false,
            bindings: DEFAULT_BINDINGS,
            overlay_position: 0,
            defaults: [50, 50],
            profiles: BTreeMap::new(),
            fixed_blue: false,
        }
    }
}
fn config_path() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("Knob")
        .join("settings.ini")
}
fn encode(s: &str) -> String {
    s.as_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join("")
}
fn decode(s: &str) -> Option<String> {
    let data = s.as_bytes();
    if data.len() % 2 != 0 || !data.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    String::from_utf8(
        data.chunks_exact(2)
            .map(|b| u8::from_str_radix(std::str::from_utf8(b).unwrap(), 16).unwrap())
            .collect(),
    )
    .ok()
}
fn parse_volumes(value: &str) -> Option<[u32; 2]> {
    let (master, spotify) = value.split_once(',')?;
    Some([
        master.parse::<u32>().ok()?.min(MASTER_BOOST_MAX),
        spotify.parse::<u32>().ok()?.min(100),
    ])
}

impl Settings {
    pub fn load() -> Self {
        let mut s = Self::default();
        if let Ok(data) = fs::read_to_string(config_path()) {
            let mut legacy_key = None;
            let mut switch_migrated = false;
            for line in data.lines() {
                let Some((key, value)) = line.split_once('=') else {
                    continue;
                };
                match key {
                    "primary" | "secondary" => {
                        if let Some((id, name)) = value.split_once(',') {
                            if let (Some(id), Some(name)) = (decode(id), decode(name)) {
                                if !id.is_empty() && !name.is_empty() {
                                    s.devices[if key == "secondary" { 1 } else { 0 }] =
                                        Some(Device { id, name });
                                }
                            }
                        }
                    }
                    "volume_defaults" => {
                        if let Some(pair) = parse_volumes(value) {
                            s.defaults = [pair[0].min(100), pair[1]];
                        }
                    }
                    "fixed_blue" => s.fixed_blue = value == "1",
                    _ if key.starts_with("profile.") => {
                        if let (Some(id), Some(pair)) = (decode(&key[8..]), parse_volumes(value)) {
                            if !id.is_empty() {
                                s.profiles.insert(id, pair);
                            }
                        }
                    }
                    "auto" => s.auto = value == "1",
                    "restore" => s.restore = value == "1",
                    "media" => s.media = value == "1",
                    "launch" => s.launch = value == "1",
                    "spotify" => s.spotify = value == "1",
                    "step" => s.step = value.parse::<u32>().unwrap_or(2).clamp(1, 10),
                    "mic_strip" => s.mic_strip = value.parse::<u32>().unwrap_or(0).min(2),
                    "hotkey" => legacy_key = value.parse::<usize>().ok().map(|v| v.min(2)),
                    "overlay_position" => {
                        s.overlay_position = value.parse::<u32>().unwrap_or(0).min(3)
                    }
                    "gate" => {
                        s.gate = value
                            .parse::<f32>()
                            .ok()
                            .filter(|v| v.is_finite())
                            .map(|v| v.clamp(0., 10.))
                    }
                    _ => {
                        if let Some(index) = key
                            .strip_prefix("bind")
                            .and_then(|i| i.parse::<usize>().ok())
                            .filter(|i| *i < s.bindings.len())
                        {
                            if let Some(binding) = parse_binding(value) {
                                s.bindings[index] = binding;
                                switch_migrated |= index == 4;
                            }
                        }
                    }
                }
            }
            if let Some(key) = legacy_key.filter(|_| !switch_migrated) {
                s.bindings[4] = Some(Binding::new(3, [b'S', b'K', b'J'][key] as u32));
            }
        }
        if s.devices[0]
            .as_ref()
            .zip(s.devices[1].as_ref())
            .is_some_and(|(a, b)| a.id == b.id)
        {
            s.devices[1] = None;
        }
        s
    }
    pub fn save(&self) -> std::io::Result<()> {
        let path = config_path();
        fs::create_dir_all(path.parent().unwrap())?;
        let mut data = format!("auto={}\nrestore={}\nmedia={}\nlaunch={}\nspotify={}\nstep={}\nmic_strip={}\noverlay_position={}\ngate={}\n",
            self.auto as u8,self.restore as u8,self.media as u8,self.launch as u8,self.spotify as u8,
            self.step,self.mic_strip,self.overlay_position,self.gate.map(|v|v.to_string()).unwrap_or_default());
        for (i, d) in self.devices.iter().enumerate() {
            if let Some(d) = d {
                data.push_str(&format!(
                    "{}={},{}\n",
                    ["primary", "secondary"][i],
                    encode(&d.id),
                    encode(&d.name)
                ));
            }
        }
        for (index, binding) in self.bindings.iter().enumerate() {
            let value =
                binding.map_or_else(|| "off".into(), |b| format!("{},{}", b.modifiers, b.key));
            data.push_str(&format!("bind{index}={value}\n"));
        }
        data.push_str(&format!(
            "volume_defaults={},{}\nfixed_blue={}\n",
            self.defaults[0], self.defaults[1], self.fixed_blue as u8
        ));
        for (id, [master, spotify]) in &self.profiles {
            data.push_str(&format!("profile.{}={master},{spotify}\n", encode(id)));
        }
        let temporary = path.with_extension("tmp");
        fs::write(&temporary, data)?;
        fs::rename(temporary, path)
    }
}

/// Manual selection is a preference until the next manual decision, not an auto-failover.
/// Disconnecting the requested device temporarily uses its counterpart.
pub fn choose(
    requested: usize,
    active: Option<usize>,
    available: [bool; 2],
    auto: bool,
    restore: bool,
) -> Option<usize> {
    if !auto {
        return None;
    }
    if let Some(a) = active {
        if available[a] && !restore {
            return Some(a);
        }
    }
    if available[requested] {
        Some(requested)
    } else if available[1 - requested] {
        Some(1 - requested)
    } else {
        None
    }
}
pub fn gain_to_percent(gain: f32) -> u32 {
    if !gain.is_finite() || gain <= -60. {
        0
    } else {
        (10f32.powf(gain / 20.) * 100.).round().clamp(0., 100.) as u32
    }
}
pub fn percent_to_gain(percent: u32) -> f32 {
    if percent == 0 {
        -60.
    } else {
        (20. * (percent.min(100) as f32 / 100.).log10()).clamp(-60., 0.)
    }
}
// Normal master levels are amplitude percentages. The twelve values above
// unity represent +1 through +12 dB, and are displayed in dB.
pub const MASTER_BOOST_MAX: u32 = 112;
pub const BOOST_START: u32 = 80;

pub fn master_to_gain(level: u32) -> f32 {
    if level > 100 {
        (level.min(MASTER_BOOST_MAX) - 100) as f32
    } else {
        percent_to_gain(level)
    }
}

pub fn gain_to_master(gain: f32) -> u32 {
    if gain.is_finite() && gain > 0.0 {
        100 + gain.round().clamp(0., 12.) as u32
    } else {
        gain_to_percent(gain)
    }
}

pub fn master_from_waveform(percent: u32, boost: bool) -> u32 {
    if !boost {
        return percent.min(100);
    }
    if percent <= BOOST_START {
        (percent * 100 + BOOST_START / 2) / BOOST_START
    } else {
        100 + ((percent.min(100) - BOOST_START) * 12 + 10) / 20
    }
}

pub fn master_waveform_fill(level: u32, boost: bool) -> u32 {
    if !boost {
        return level.min(100);
    }
    if level <= 100 {
        (level * BOOST_START + 50) / 100
    } else {
        BOOST_START + ((level.min(MASTER_BOOST_MAX) - 100) * 20 + 6) / 12
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failover_restore() {
        assert_eq!(choose(0, Some(0), [false, true], true, true), Some(1));
        assert_eq!(choose(0, Some(1), [true, true], true, true), Some(0));
        assert_eq!(choose(0, Some(1), [true, true], true, false), Some(1));
    }
    #[test]
    fn manual_and_unavailable() {
        assert_eq!(choose(1, Some(1), [true, true], true, true), Some(1));
        assert_eq!(choose(1, Some(1), [true, false], true, true), Some(0));
        assert_eq!(choose(0, None, [false, false], true, true), None);
        assert_eq!(choose(0, None, [true, true], false, true), None);
    }
    #[test]
    fn waveform_hit_mapping() {
        assert_eq!(waveform_percent(-5, 20, 101), 0);
        assert_eq!(waveform_percent(20, 20, 101), 0);
        assert_eq!(waveform_percent(70, 20, 101), 50);
        assert_eq!(waveform_percent(120, 20, 101), 100);
        assert_eq!(waveform_percent(300, 20, 101), 100);
    }

    #[test]
    fn binding_config() {
        assert_eq!(parse_binding("off"), Some(None));
        assert_eq!(parse_binding("7,107"), Some(Some(Binding::new(7, 107))));
        assert_eq!(parse_binding("16,107"), None);
        assert_eq!(parse_binding("0,0"), None);
    }

    #[test]
    fn profile_values_are_independent_and_bounded() {
        assert_eq!(parse_volumes("35,72"), Some([35, 72]));
        assert_eq!(parse_volumes("123,0"), Some([MASTER_BOOST_MAX, 0]));
        assert_eq!(parse_volumes("35,"), None);
        let id = "{0.0.0.00000000}.{device}";
        assert_eq!(decode(&encode(id)).as_deref(), Some(id));
    }
    #[test]
    fn primary_boost_has_a_unity_boundary_and_twelve_db_ceiling() {
        assert_eq!(master_from_waveform(80, true), 100);
        assert_eq!(master_from_waveform(100, true), MASTER_BOOST_MAX);
        assert_eq!(master_from_waveform(100, false), 100);
        assert_eq!(master_waveform_fill(100, true), 80);
        assert_eq!(master_waveform_fill(MASTER_BOOST_MAX, true), 100);
        assert_eq!(master_to_gain(MASTER_BOOST_MAX), 12.);
        assert_eq!(gain_to_master(12.), MASTER_BOOST_MAX);
        assert_eq!(percent_to_gain(MASTER_BOOST_MAX), 0.);
    }
    #[test]
    fn gains() {
        for p in 0..=100 {
            assert_eq!(gain_to_percent(percent_to_gain(p)), p);
        }
    }
    #[test]
    fn utf8_config() {
        let s = "Headphones = 🎧";
        assert_eq!(decode(&encode(s)), Some(s.into()));
        assert_eq!(decode("é"), None);
    }
}
