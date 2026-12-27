//! WH-1000XM6 MDR V2 payloads, adapted from Nullpoint and libmdr. See NOTICE.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::frame::{Frame, TABLE_1, TABLE_2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Query {
    pub(crate) table: u8,
    pub(crate) command: u8,
    pub(crate) kind: u8,
}

impl Query {
    pub(crate) const fn new(command: u8, kind: u8) -> Self {
        Self {
            table: TABLE_1,
            command,
            kind,
        }
    }

    pub(crate) const fn peripheral(kind: u8) -> Self {
        Self {
            table: TABLE_2,
            command: 0x36,
            kind,
        }
    }

    pub(crate) fn request(self) -> Vec<u8> {
        let mut payload = vec![self.command, self.kind];
        if self.table == TABLE_1 && self.command == 0xd0 {
            payload.push(1); // Request English general-setting metadata.
        }
        payload
    }

    pub(crate) fn matches(self, frame: &Frame) -> bool {
        if frame.kind != self.table || frame.payload.first() != Some(&(self.command + 1)) {
            return false;
        }
        let Some(&kind) = frame.payload.get(1) else {
            return false;
        };
        kind == self.kind
            || (self.command == 0x66
                && matches!(self.kind, 0x17 | 0x19)
                && matches!(kind, 0x17 | 0x19))
            || (self.command == 0x56 && matches!(kind, 0x00 | 0x04))
            || (self.table == TABLE_2 && self.command == 0x36 && matches!(kind, 0x00 | 0x02))
    }
}

pub(crate) const PROTOCOL_INFO: Query = Query::new(0x00, 0);
pub(crate) const MODEL: Query = Query::new(0x04, 1);
pub(crate) const FIRMWARE: Query = Query::new(0x04, 2);
pub(crate) const FUNCTIONS: Query = Query::new(0x06, 0);
pub(crate) const FUNCTIONS_T2: Query = Query {
    table: TABLE_2,
    ..FUNCTIONS
};

pub(crate) fn functions(payload: &[u8]) -> Option<Vec<u8>> {
    let pairs = payload.get(3..3 + usize::from(*payload.get(2)?) * 2)?;
    Some(
        pairs
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| pair[0])
            .collect(),
    )
}

pub(crate) fn device_string(payload: &[u8]) -> Option<String> {
    let bytes = payload.get(3..3 + usize::from(*payload.get(2)?))?;
    Some(String::from_utf8_lossy(bytes).into_owned())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum NoiseMode {
    Cancel,
    Ambient,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Noise {
    pub(crate) mode: NoiseMode,
    pub(crate) level: u8,
    pub(crate) voice: bool,
    pub(crate) auto: Option<(bool, u8)>,
    kind: u8,
    effect_mode: u8,
}

impl Noise {
    fn decode(payload: &[u8]) -> Option<Self> {
        let [_, kind, 1, active, effect_mode, voice, level, tail @ ..] = payload else {
            return None;
        };
        let auto = match (*kind, tail) {
            (0x17, []) => None,
            (0x19, [enabled @ 0..=1, sensitivity @ 0..=2]) => Some((*enabled == 1, *sensitivity)),
            _ => return None,
        };
        let mode = match (*active, *effect_mode) {
            (0, 0..=1) => NoiseMode::Off,
            (1, 0) => NoiseMode::Cancel,
            (1, 1) => NoiseMode::Ambient,
            _ => return None,
        };
        if *level > 20 || *voice > 1 {
            return None;
        }
        Some(Self {
            mode,
            level: *level,
            voice: *voice == 1,
            auto,
            kind: *kind,
            effect_mode: *effect_mode,
        })
    }

    pub(crate) fn query(self) -> Query {
        Query::new(0x66, self.kind)
    }

    pub(crate) fn encode(self) -> Vec<u8> {
        let mode = match self.mode {
            NoiseMode::Cancel => 0,
            NoiseMode::Ambient => 1,
            NoiseMode::Off => self.effect_mode,
        };
        let mut payload = vec![
            0x68,
            self.kind,
            1,
            u8::from(self.mode != NoiseMode::Off),
            mode,
            u8::from(self.voice),
            self.level.clamp(1, 20),
        ];
        if let Some((enabled, sensitivity)) = self.auto {
            payload.extend([u8::from(enabled), sensitivity]);
        }
        payload
    }
}

#[derive(Clone, Copy)]
pub(crate) enum NoiseChange {
    Mode(NoiseMode),
    Level(u8),
    Voice(bool),
    Automatic(bool),
    Sensitivity(u8),
}

impl NoiseChange {
    pub(crate) fn apply(self, mut noise: Noise) -> Option<Noise> {
        if let Self::Mode(mode) = self {
            noise.mode = mode;
            return Some(noise);
        }
        if noise.mode != NoiseMode::Ambient {
            return None;
        }
        match self {
            Self::Level(level) if noise.auto.is_none_or(|(on, _)| !on) => {
                noise.level = level.clamp(1, 20)
            }
            Self::Voice(voice) => noise.voice = voice,
            Self::Automatic(on) => noise.auto.as_mut()?.0 = on,
            Self::Sensitivity(sensitivity @ 0..=2) if noise.auto.is_some_and(|(on, _)| on) => {
                noise.auto.as_mut()?.1 = sensitivity;
            }
            _ => return None,
        }
        Some(noise)
    }

    pub(crate) fn confirms(self, noise: Noise) -> bool {
        match self {
            Self::Mode(mode) => noise.mode == mode,
            Self::Level(level) => noise.level == level.clamp(1, 20),
            Self::Voice(voice) => noise.voice == voice,
            Self::Automatic(on) => noise.auto.is_some_and(|(actual, _)| actual == on),
            Self::Sensitivity(sensitivity) => noise.auto == Some((true, sensitivity)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Equalizer {
    pub(crate) preset: u8,
    pub(crate) bands: Option<[i8; 10]>,
}

pub(crate) const CUSTOM_EQ: u8 = 0xa0;
pub(crate) const EQ: Query = Query::new(0x56, 0);
pub(crate) const EQ_CAPABILITY: Query = Query::new(0x50, 0x04);

impl Equalizer {
    fn decode(payload: &[u8]) -> Option<Self> {
        let [_, 0x00 | 0x04, preset, count, steps @ ..] = payload else {
            return None;
        };
        let steps = steps.get(..usize::from(*count))?;
        let bands = <&[u8; 10]>::try_from(steps)
            .ok()
            .filter(|steps| steps.iter().all(|&step| step <= 12))
            .map(|steps| steps.map(|step| step as i8 - 6));
        Some(Self {
            preset: *preset,
            bands,
        })
    }

    pub(crate) fn encode(preset: u8, bands: Option<[i8; 10]>) -> Vec<u8> {
        let mut payload = vec![0x58, 0, preset, 0];
        if let Some(bands) = bands {
            payload[3] = 10;
            payload.extend(bands.map(|gain| (gain.clamp(-6, 6) + 6) as u8));
        }
        payload
    }
}

fn eq_presets(payload: &[u8]) -> Option<Vec<u8>> {
    let [0x51, 0x00 | 0x04, 10, 13, count, entry @ ..] = payload else {
        return None;
    };
    let mut entry = entry;
    let mut presets = Vec::new();
    for _ in 0..*count {
        let [preset, length, rest @ ..] = entry else {
            return None;
        };
        entry = rest.get(usize::from(*length)..)?;
        presets.push(*preset);
    }
    Some(presets)
}

pub(crate) fn preset_label(id: u8) -> String {
    match id {
        0 => "Off",
        0x20 => "Gaming",
        0x30 => "Heavy",
        0x31 => "Clear",
        0x32 => "Hard",
        0x33 => "Soft",
        CUSTOM_EQ => "Custom",
        0xa1..=0xa5 => return format!("User {}", id - CUSTOM_EQ),
        _ => return format!("Preset {id:02X}"),
    }
    .into()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PairedDevice {
    pub(crate) address: String,
    pub(crate) slot: u8,
    pub(crate) name: String,
    pub(crate) playing: bool,
    pub(crate) major_class: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Multipoint {
    pub(crate) devices: Vec<PairedDevice>,
    pub(crate) kind: u8,
}

fn bluetooth_address(bytes: &[u8]) -> Option<String> {
    if bytes.len() != 17
        || !bytes.iter().enumerate().all(|(ix, byte)| {
            if ix % 3 == 2 {
                *byte == b':'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
    {
        return None;
    }
    Some(std::str::from_utf8(bytes).ok()?.to_ascii_uppercase())
}

impl Multipoint {
    fn decode(payload: &[u8]) -> Option<Self> {
        let [_, kind @ (0 | 2), count, entry @ ..] = payload else {
            return None;
        };
        let mut entry = entry;
        let mut devices = Vec::new();
        for _ in 0..*count {
            let address = bluetooth_address(entry.get(..17)?)?;
            let slot = *entry.get(17)?;
            let (major_class, name) = if *kind == 2 {
                match entry.get(18..)? {
                    [_, middle, _, name @ ..] => (*middle & 0x1f, name),
                    _ => return None,
                }
            } else {
                (0, entry.get(18..)?)
            };
            let (&len, name) = name.split_first()?;
            let (name, rest) = name.split_at_checked(usize::from(len))?;
            devices.push(PairedDevice {
                address,
                slot,
                major_class,
                playing: false,
                name: String::from_utf8_lossy(name).into_owned(),
            });
            entry = rest;
        }
        let &active = entry.first()?;
        for device in &mut devices {
            device.playing = device.slot != 0 && device.slot == active;
        }
        devices.sort_by_key(|device| (device.slot == 0, device.slot, !device.playing));
        Some(Self {
            devices,
            kind: *kind,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Battery {
    pub(crate) level: u8,
    pub(crate) charging: u8,
}

impl Battery {
    pub(crate) const DISCHARGING: u8 = 0;
    pub(crate) const CHARGING: u8 = 1;
    pub(crate) const FULL: u8 = 3;

    pub(crate) fn is_charging(self) -> bool {
        self.charging == Self::CHARGING
    }

    pub(crate) fn is_plugged_in(self) -> bool {
        matches!(self.charging, Self::CHARGING | Self::FULL)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SwitchSetting {
    Dsee,
    SpeakToChat,
    PauseOnRemoval,
    HeadGestures,
}

impl SwitchSetting {
    pub(crate) const ALL: [Self; 4] = [
        Self::Dsee,
        Self::SpeakToChat,
        Self::PauseOnRemoval,
        Self::HeadGestures,
    ];

    pub(crate) fn setting(self) -> Setting {
        match self {
            Self::Dsee => Setting::Dsee,
            Self::SpeakToChat => Setting::Speak,
            Self::PauseOnRemoval => Setting::WearPause,
            Self::HeadGestures => Setting::HeadGestures,
        }
    }

    pub(crate) fn value(self, enabled: bool) -> u8 {
        // DSEE uses OnOff. These system parameters use EnableDisable.
        u8::from(enabled == (self == Self::Dsee))
    }

    pub(crate) fn read(self, state: &State) -> Option<bool> {
        let &(value, _) = state.settings.get(&self.setting())?;
        (value <= 1).then(|| value == self.value(true))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PlaybackAction {
    Pause,
    Next,
    Previous,
    Play,
}

impl PlaybackAction {
    pub(crate) fn wire(self) -> u8 {
        match self {
            Self::Pause => 1,
            Self::Next => 2,
            Self::Previous => 3,
            Self::Play => 7,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Setting {
    Dsee,
    Speak,
    SpeakDetails,
    WearPause,
    HeadGestures,
    AutoPower,
    Upmix,
    Cinema,
    BackgroundMusic,
    NoiseButton,
    Volume,
    Codec,
    Playback,
    GuidanceVolume,
}

impl Setting {
    pub(crate) const ALL: [Self; 14] = [
        Self::Dsee,
        Self::Speak,
        Self::SpeakDetails,
        Self::WearPause,
        Self::HeadGestures,
        Self::AutoPower,
        Self::Upmix,
        Self::Cinema,
        Self::BackgroundMusic,
        Self::NoiseButton,
        Self::Volume,
        Self::Codec,
        Self::Playback,
        Self::GuidanceVolume,
    ];

    pub(crate) fn capability(self) -> u8 {
        match self {
            Self::Dsee => 0xe2,
            Self::Speak | Self::SpeakDetails => 0xfc,
            Self::WearPause => 0xf1,
            Self::HeadGestures => 0xff,
            Self::AutoPower => 0x25,
            Self::Upmix => 0xec,
            Self::Cinema => 0xe5,
            Self::BackgroundMusic => 0xeb,
            Self::NoiseButton => 0x69,
            Self::GuidanceVolume => 0x42,
            Self::Codec => 0x12,
            Self::Volume | Self::Playback => 0xa1,
        }
    }

    pub(crate) fn query(self) -> Query {
        let (command, kind) = match self {
            Self::Dsee => (0xe6, 1),
            Self::Speak => (0xf6, 0x0c),
            Self::SpeakDetails => (0xfa, 0x0c),
            Self::WearPause => (0xf6, 1),
            Self::HeadGestures => (0xf6, 0x0f),
            Self::AutoPower => (0x26, 5),
            Self::Upmix => (0xe6, 0x0a),
            Self::Cinema => (0xe6, 4),
            Self::BackgroundMusic => (0xe6, 9),
            Self::NoiseButton => (0x66, 0x30),
            Self::Volume => (0xa6, 0x20),
            Self::Codec => (0x12, 2),
            Self::Playback => (0xa2, 1),
            Self::GuidanceVolume => {
                return Query {
                    table: TABLE_2,
                    command: 0x46,
                    kind: 0x20,
                };
            }
        };
        Query::new(command, kind)
    }

    pub(crate) fn encode(self, value: u8, secondary: u8) -> Option<Vec<u8>> {
        let bytes: &[u8] = match (self, value, secondary) {
            (Self::Dsee | Self::WearPause | Self::HeadGestures | Self::Cinema, 0..=1, _) => {
                &[value]
            }
            (Self::Speak, 0..=1, _) => &[value, 1], // Disable Speak-to-Chat preview mode.
            (Self::SpeakDetails, 0..=2, 0..=3) => &[value, secondary],
            (Self::BackgroundMusic, 0..=1, 0..=2) => &[value, secondary],
            (Self::NoiseButton, 1..=4, _) | (Self::GuidanceVolume, 0..=2 | 0xfe..=0xff, _) => {
                &[value]
            }
            (Self::AutoPower, 0x00..=0x04 | 0x10 | 0x11, _) => &[value, secondary],
            (Self::Upmix, 0..=3, _) | (Self::Volume, 0..=30, _) => &[value],
            _ => return None,
        };
        let query = self.query();
        let mut payload = vec![query.command + 2, query.kind];
        payload.extend(bytes);
        Some(payload)
    }

    fn decode(self, payload: &[u8]) -> Option<(u8, u8)> {
        let value = *payload.get(2)?;
        let secondary = match self {
            Self::SpeakDetails | Self::Playback | Self::BackgroundMusic => *payload.get(3)?,
            Self::AutoPower => payload.get(3).copied().filter(|v| *v <= 4).unwrap_or(0),
            _ => 0,
        };
        Some((value, secondary))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum GeneralSetting {
    Multipoint,
    TouchPanel,
    Sidetone,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct State {
    pub(crate) firmware: String,
    pub(crate) battery: Option<Battery>,
    pub(crate) noise: Option<Noise>,
    pub(crate) eq: Option<Equalizer>,
    pub(crate) presets: Option<Vec<u8>>,
    pub(crate) multipoint: Option<Multipoint>,
    pub(crate) source_switch: bool,
    pub(crate) controller_address: Option<u64>,
    pub(crate) settings: BTreeMap<Setting, (u8, u8)>,
    pub(crate) general_slots: BTreeMap<u8, GeneralSetting>,
    pub(crate) general_settings: BTreeMap<GeneralSetting, bool>,
    pub(crate) listening_available: BTreeMap<u8, bool>,
    pub(crate) power_off: bool,
}

impl State {
    pub(crate) fn apply(&mut self, frame: &Frame) {
        if frame.kind == TABLE_2 {
            if matches!(frame.payload.first(), Some(0x37 | 0x39))
                && let Some(devices) = Multipoint::decode(&frame.payload)
            {
                self.multipoint = Some(devices);
            }
            if let [0x47 | 0x49, 0x20, volume @ (0..=2 | 0xfe..=0xff), ..] =
                frame.payload.as_slice()
            {
                self.settings.insert(Setting::GuidanceVolume, (*volume, 0));
            }
            return;
        }
        if frame.kind != TABLE_1 {
            return;
        }
        match frame.payload.as_slice() {
            [0x23 | 0x25, 0 | 8, level @ 0..=100, charging @ 0..=3, ..] => {
                self.battery = Some(Battery {
                    level: *level,
                    charging: *charging,
                });
            }
            [0x67 | 0x69, ..] => {
                if let Some(noise) = Noise::decode(&frame.payload) {
                    self.noise = Some(noise);
                }
                if let [_, 0x30, button @ 1..=4] = frame.payload.as_slice() {
                    self.settings.insert(Setting::NoiseButton, (*button, 0));
                }
            }
            [0x57 | 0x59, ..] => {
                if let Some(eq) = Equalizer::decode(&frame.payload) {
                    self.eq = Some(eq);
                }
            }
            [0x51, ..] => {
                if let Some(presets) = eq_presets(&frame.payload) {
                    self.presets = Some(presets);
                }
            }
            [0xd1, slot @ 0xd1..=0xd4, 0, 1, len, rest @ ..] => {
                let setting = match rest.get(..usize::from(*len)) {
                    Some(b"MULTIPOINT_SETTING") => GeneralSetting::Multipoint,
                    Some(b"TOUCH_PANEL_SETTING") => GeneralSetting::TouchPanel,
                    Some(b"SIDETONE_SETTING") => GeneralSetting::Sidetone,
                    _ => return,
                };
                self.general_slots.insert(*slot, setting);
            }
            [0xd7 | 0xd9, slot, 0, setting @ 0..=1, ..] => {
                if let Some(&key) = self.general_slots.get(slot) {
                    self.general_settings.insert(key, *setting == 0);
                }
            }
            [0xe3 | 0xe5, kind @ (4 | 9), status @ 0..=1, ..] => {
                self.listening_available.insert(*kind, *status == 0);
            }
            [command, kind, ..] => {
                for setting in Setting::ALL {
                    let query = setting.query();
                    if query.table == frame.kind
                        && *kind == query.kind
                        && (*command == query.command + 1 || *command == query.command + 3)
                        && let Some(value) = setting.decode(&frame.payload)
                    {
                        self.settings.insert(setting, value);
                        return;
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xm6_ambient_round_trip_preserves_auto_fields() {
        let mut noise = Noise::decode(&[0x67, 0x19, 1, 1, 1, 0, 12, 1, 2]).unwrap();
        noise.mode = NoiseMode::Cancel;
        assert_eq!(noise.encode(), [0x68, 0x19, 1, 1, 0, 0, 12, 1, 2]);
        assert!(Noise::decode(&[0x69, 0x19, 0, 1, 1, 0, 12, 1, 2]).is_none());
    }

    #[test]
    fn ten_band_eq_and_unknown_shape() {
        let mut payload = vec![0x57, 0, CUSTOM_EQ, 10];
        payload.extend([0, 2, 3, 5, 6, 6, 7, 9, 10, 12]);
        let eq = Equalizer::decode(&payload).unwrap();
        assert_eq!(eq.bands.unwrap(), [-6, -4, -3, -1, 0, 0, 1, 3, 4, 6]);
        assert_eq!(&Equalizer::encode(CUSTOM_EQ, eq.bands)[1..], &payload[1..]);
        assert!(
            Equalizer::decode(&[0x57, 0, CUSTOM_EQ, 1, 6])
                .unwrap()
                .bands
                .is_none()
        );
        assert!(Equalizer::decode(&payload[..10]).is_none());
    }

    #[test]
    fn playback_right_matches_connected_slot_and_list_requires_complete_entries() {
        let mut payload = vec![0x37, 2, 2];
        payload.extend(b"00:11:22:33:44:55\x00\xff\xff\xff\x00");
        payload.extend(b"00:11:22:33:44:66\x02\x00\x02\x00\x05Phone\x02");
        let list = Multipoint::decode(&payload).unwrap();
        assert_eq!(list.devices[0].name, "Phone");
        assert_eq!(list.devices[0].slot, 2);
        assert!(list.devices[0].playing);
        assert!(!list.devices[1].playing);
        assert!(Multipoint::decode(&payload[..payload.len() - 1]).is_none());
    }

    #[test]
    fn replies_match_table_and_inquiry() {
        let query = Setting::Speak.query();
        let mut frame = Frame {
            kind: TABLE_2,
            sequence: 0,
            payload: vec![0xf7, 0x0c, 1, 1],
        };
        assert!(!query.matches(&frame));
        frame.kind = TABLE_1;
        assert!(query.matches(&frame));
        frame.payload[1] = 0x01;
        assert!(!query.matches(&frame));
        assert_eq!(Setting::Speak.encode(0, 0).unwrap(), [0xf8, 0x0c, 0, 1]);
    }
}
