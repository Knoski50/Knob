use std::{fs, path::PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    pub id: String,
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
    pub hotkey: u32,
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
            hotkey: 0,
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
impl Settings {
    pub fn load() -> Self {
        let mut s = Self::default();
        if let Ok(data) = fs::read_to_string(config_path()) {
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
                    "auto" => s.auto = value == "1",
                    "restore" => s.restore = value == "1",
                    "media" => s.media = value == "1",
                    "launch" => s.launch = value == "1",
                    "spotify" => s.spotify = value == "1",
                    "step" => s.step = value.parse::<u32>().unwrap_or(2).clamp(1, 10),
                    "mic_strip" => s.mic_strip = value.parse::<u32>().unwrap_or(0).min(2),
                    "hotkey" => s.hotkey = value.parse::<u32>().unwrap_or(0).min(2),
                    "gate" => {
                        s.gate = value
                            .parse::<f32>()
                            .ok()
                            .filter(|v| v.is_finite())
                            .map(|v| v.clamp(0., 10.))
                    }
                    _ => {}
                }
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
        let mut data = format!("auto={}\nrestore={}\nmedia={}\nlaunch={}\nspotify={}\nstep={}\nmic_strip={}\nhotkey={}\ngate={}\n",
            self.auto as u8,self.restore as u8,self.media as u8,self.launch as u8,self.spotify as u8,
            self.step,self.mic_strip,self.hotkey,self.gate.map(|v|v.to_string()).unwrap_or_default());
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
