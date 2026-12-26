//! Minimal 4-function C ABI bridge for the WinUI 3 host.
//! Pattern adapted from Sonago (MIT License). See NOTICE.

use std::{
    collections::BTreeMap,
    ffi::{CStr, CString, c_char},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{App, Connection, NotificationPayload, Wake, start, stop, with_app};
use crate::{
    Result,
    bluetooth::{Headset, address_text},
    preferences::Preferences,
    protocol::{
        GeneralSetting, NoiseChange, NoiseMode, PlaybackAction, Setting, SwitchSetting,
        preset_label,
    },
    session::{Change, DeviceAction},
    tray::{self, PlacementTarget},
};

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum Command {
    Drain,
    Snapshot,
    Scan,
    Connect {
        address: u64,
    },
    Disconnect,
    SetNoiseMode {
        mode: NoiseModeDto,
    },
    SetAmbientLevel {
        level: u8,
    },
    SetFocusVoice {
        enabled: bool,
    },
    SetAutoAmbient {
        enabled: bool,
    },
    SetAmbientSensitivity {
        sensitivity: u8,
    },
    SetEqualizer {
        preset: u8,
        bands: Option<[i8; 10]>,
    },
    SetSwitch {
        setting: SwitchSettingDto,
        enabled: bool,
    },
    SetSetting {
        setting: SettingDto,
        value: u8,
        #[serde(default)]
        secondary: u8,
    },
    SetGeneral {
        setting: GeneralSettingDto,
        enabled: bool,
    },
    Playback {
        control: PlaybackActionDto,
    },
    DeviceAction {
        address: String,
        operation: DeviceActionDto,
    },
    RefreshDevices,
    PowerOff,
    UpdatePreferences {
        preferences: Preferences,
    },
    PlaceFlyout {
        width: i32,
        height: i32,
    },
    PlaceTrayMenu {
        width: i32,
        height: i32,
    },
    PointerOverTray {
        require_press: bool,
    },
    WatchOutsideClicks {
        watch: bool,
    },
    FocusTray,
    TrayNotify {
        title: String,
        body: String,
        sound: bool,
    },
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum NoiseModeDto {
    Cancel,
    Ambient,
    Off,
}

impl From<NoiseMode> for NoiseModeDto {
    fn from(value: NoiseMode) -> Self {
        match value {
            NoiseMode::Cancel => Self::Cancel,
            NoiseMode::Ambient => Self::Ambient,
            NoiseMode::Off => Self::Off,
        }
    }
}

impl From<NoiseModeDto> for NoiseMode {
    fn from(value: NoiseModeDto) -> Self {
        match value {
            NoiseModeDto::Cancel => Self::Cancel,
            NoiseModeDto::Ambient => Self::Ambient,
            NoiseModeDto::Off => Self::Off,
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SwitchSettingDto {
    Dsee,
    SpeakToChat,
    PauseOnRemoval,
    HeadGestures,
}

impl From<SwitchSettingDto> for SwitchSetting {
    fn from(value: SwitchSettingDto) -> Self {
        match value {
            SwitchSettingDto::Dsee => Self::Dsee,
            SwitchSettingDto::SpeakToChat => Self::SpeakToChat,
            SwitchSettingDto::PauseOnRemoval => Self::PauseOnRemoval,
            SwitchSettingDto::HeadGestures => Self::HeadGestures,
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SettingDto {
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

impl From<SettingDto> for Setting {
    fn from(value: SettingDto) -> Self {
        match value {
            SettingDto::Dsee => Self::Dsee,
            SettingDto::Speak => Self::Speak,
            SettingDto::SpeakDetails => Self::SpeakDetails,
            SettingDto::WearPause => Self::WearPause,
            SettingDto::HeadGestures => Self::HeadGestures,
            SettingDto::AutoPower => Self::AutoPower,
            SettingDto::Upmix => Self::Upmix,
            SettingDto::Cinema => Self::Cinema,
            SettingDto::BackgroundMusic => Self::BackgroundMusic,
            SettingDto::NoiseButton => Self::NoiseButton,
            SettingDto::Volume => Self::Volume,
            SettingDto::Codec => Self::Codec,
            SettingDto::Playback => Self::Playback,
            SettingDto::GuidanceVolume => Self::GuidanceVolume,
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum GeneralSettingDto {
    Multipoint,
    TouchPanel,
    Sidetone,
}

impl From<GeneralSettingDto> for GeneralSetting {
    fn from(value: GeneralSettingDto) -> Self {
        match value {
            GeneralSettingDto::Multipoint => Self::Multipoint,
            GeneralSettingDto::TouchPanel => Self::TouchPanel,
            GeneralSettingDto::Sidetone => Self::Sidetone,
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum PlaybackActionDto {
    Pause,
    Next,
    Previous,
    Play,
}

impl From<PlaybackActionDto> for PlaybackAction {
    fn from(value: PlaybackActionDto) -> Self {
        match value {
            PlaybackActionDto::Pause => Self::Pause,
            PlaybackActionDto::Next => Self::Next,
            PlaybackActionDto::Previous => Self::Previous,
            PlaybackActionDto::Play => Self::Play,
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum DeviceActionDto {
    Connect,
    Disconnect,
    SwitchAudio,
}

impl From<DeviceActionDto> for DeviceAction {
    fn from(value: DeviceActionDto) -> Self {
        match value {
            DeviceActionDto::Connect => Self::Connect,
            DeviceActionDto::Disconnect => Self::Disconnect,
            DeviceActionDto::SwitchAudio => Self::SwitchAudio,
        }
    }
}

#[derive(Serialize)]
struct HeadsetDto {
    address: u64,
    address_text: String,
    connected: bool,
}

#[derive(Serialize)]
struct BatteryDto {
    level: u8,
    charging: u8,
}

#[derive(Serialize)]
struct NoiseDto {
    mode: NoiseModeDto,
    level: u8,
    voice: bool,
    auto_supported: bool,
    auto_enabled: bool,
    auto_sensitivity: u8,
}

#[derive(Serialize)]
struct PresetChoiceDto {
    id: u8,
    label: String,
}

#[derive(Serialize)]
struct EqualizerDto {
    preset: u8,
    bands: Option<[i8; 10]>,
    presets: Vec<PresetChoiceDto>,
}

#[derive(Serialize)]
struct PairedDeviceDto {
    address: String,
    slot: u8,
    name: String,
    playing: bool,
    major_class: u8,
    is_local: bool,
}

#[derive(Serialize)]
struct MultipointDto {
    devices: Vec<PairedDeviceDto>,
    connected_count: usize,
    source_switch: bool,
}

#[derive(Serialize)]
struct SnapshotDto {
    connection: Connection,
    syncing: bool,
    busy: bool,
    error: Option<String>,
    firmware: String,
    headsets: Vec<HeadsetDto>,
    battery: Option<BatteryDto>,
    noise: Option<NoiseDto>,
    eq: Option<EqualizerDto>,
    multipoint: Option<MultipointDto>,
    switches: BTreeMap<&'static str, bool>,
    settings: BTreeMap<&'static str, [u8; 2]>,
    general_settings: BTreeMap<&'static str, bool>,
    listening_available: BTreeMap<u8, bool>,
    power_off: bool,
    preferences: Preferences,
}

#[derive(Serialize)]
struct DrainDto {
    actions: Vec<&'static str>,
    notifications: Vec<NotificationPayload>,
    state_changed: bool,
}

#[derive(Serialize)]
struct Reply {
    value: Value,
    error: Option<String>,
}

fn value(data: impl Serialize) -> Result<Value> {
    Ok(serde_json::to_value(data)?)
}

fn reply(result: Result<Value>) -> *mut c_char {
    let reply = match result {
        Ok(value) => Reply { value, error: None },
        Err(err) => Reply {
            value: Value::Null,
            error: Some(err.to_string()),
        },
    };
    CString::new(serde_json::to_vec(&reply).unwrap())
        .unwrap()
        .into_raw()
}

// Host calls xm6_start, xm6_invoke, and xm6_stop exclusively on the WinUI dispatcher thread.
#[unsafe(no_mangle)]
extern "C" fn xm6_start(wake: Option<Wake>) -> *mut c_char {
    reply((|| {
        let wake = wake.ok_or("A dispatcher wake callback is required.")?;
        value(start(wake)?)
    })())
}

#[unsafe(no_mangle)]
extern "C" fn xm6_invoke(command: *const c_char) -> *mut c_char {
    reply((|| {
        if command.is_null() {
            return Err("A command is required.".into());
        }
        let command = unsafe { CStr::from_ptr(command) };
        let command = serde_json::from_slice(command.to_bytes())?;
        with_app(|app| app.invoke(command))
    })())
}

#[unsafe(no_mangle)]
extern "C" fn xm6_free(pointer: *mut c_char) {
    if !pointer.is_null() {
        drop(unsafe { CString::from_raw(pointer) });
    }
}

#[unsafe(no_mangle)]
extern "C" fn xm6_stop() {
    stop();
}

impl App {
    fn invoke(&mut self, command: Command) -> Result<Value> {
        match command {
            Command::Drain => {
                let mut actions = Vec::new();
                let mut notifications = Vec::new();
                let state_changed = self.drain(&mut actions, &mut notifications);
                value(DrainDto {
                    actions,
                    notifications,
                    state_changed,
                })
            }
            Command::Snapshot => value(self.snapshot()),
            Command::Scan => {
                self.scan();
                value(())
            }
            Command::Connect { address } => {
                let headset = self
                    .headsets
                    .iter()
                    .find(|headset| headset.address == address)
                    .copied()
                    .unwrap_or(Headset {
                        address,
                        connected: false,
                    });
                self.connect(headset);
                value(())
            }
            Command::Disconnect => {
                self.disconnect();
                value(())
            }
            Command::SetNoiseMode { mode } => {
                self.change(Change::Noise(NoiseChange::Mode(mode.into())));
                value(())
            }
            Command::SetAmbientLevel { level } => {
                self.change(Change::Noise(NoiseChange::Level(level)));
                value(())
            }
            Command::SetFocusVoice { enabled } => {
                self.change(Change::Noise(NoiseChange::Voice(enabled)));
                value(())
            }
            Command::SetAutoAmbient { enabled } => {
                self.change(Change::Noise(NoiseChange::Automatic(enabled)));
                value(())
            }
            Command::SetAmbientSensitivity { sensitivity } => {
                self.change(Change::Noise(NoiseChange::Sensitivity(sensitivity)));
                value(())
            }
            Command::SetEqualizer { preset, bands } => {
                self.change(Change::Equalizer { preset, bands });
                value(())
            }
            Command::SetSwitch { setting, enabled } => {
                self.change(Change::Switch(setting.into(), enabled));
                value(())
            }
            Command::SetSetting {
                setting,
                value: v,
                secondary,
            } => {
                self.change(Change::Setting(setting.into(), v, secondary));
                value(())
            }
            Command::SetGeneral { setting, enabled } => {
                self.change(Change::General(setting.into(), enabled));
                value(())
            }
            Command::Playback { control } => {
                self.change(Change::Playback(control.into()));
                value(())
            }
            Command::DeviceAction { address, operation } => {
                self.change(Change::Device {
                    address,
                    action: operation.into(),
                });
                value(())
            }
            Command::RefreshDevices => {
                self.change(Change::RefreshDevices);
                value(())
            }
            Command::PowerOff => {
                self.change(Change::PowerOff);
                value(())
            }
            Command::UpdatePreferences { preferences } => {
                self.apply_preferences(preferences)?;
                value(())
            }
            Command::PlaceFlyout { width, height } => {
                let anchor = *self
                    .anchor
                    .get_or_insert_with(|| tray::anchor(self.tray.rect()));
                value(tray::placement(
                    anchor,
                    width,
                    height,
                    PlacementTarget::Panel,
                )?)
            }
            Command::PlaceTrayMenu { width, height } => value(tray::placement(
                self.anchor
                    .unwrap_or_else(|| tray::anchor(self.tray.rect())),
                width,
                height,
                PlacementTarget::TrayMenu,
            )?),
            Command::PointerOverTray { require_press } => value(
                (!require_press || tray::left_button_down())
                    && tray::over_icon(self.tray.hwnd, tray::cursor()),
            ),
            Command::WatchOutsideClicks { watch } => value(self.tray.watch_outside_clicks(watch)),
            Command::FocusTray => {
                self.tray.focus();
                value(())
            }
            Command::TrayNotify { title, body, sound } => {
                self.tray.notify_balloon(&title, &body, sound);
                value(())
            }
        }
    }

    fn snapshot(&self) -> SnapshotDto {
        let state = &self.state;
        let headsets = self
            .headsets
            .iter()
            .map(|h| HeadsetDto {
                address: h.address,
                address_text: address_text(h.address),
                connected: h.connected,
            })
            .collect();

        let battery = state.battery.map(|b| BatteryDto {
            level: b.level,
            charging: b.charging,
        });

        let noise = state.noise.map(|n| NoiseDto {
            mode: n.mode.into(),
            level: n.level,
            voice: n.voice,
            auto_supported: n.auto.is_some(),
            auto_enabled: n.auto.is_some_and(|(on, _)| on),
            auto_sensitivity: n.auto.map_or(0, |(_, sens)| sens),
        });

        let eq = state.eq.as_ref().map(|eq| {
            let mut presets = state.presets.clone().unwrap_or_default();
            if !presets.contains(&eq.preset) {
                presets.insert(0, eq.preset);
            }
            let choices = presets
                .into_iter()
                .filter(|&id| id != crate::protocol::CUSTOM_EQ || id == eq.preset)
                .map(|id| PresetChoiceDto {
                    id,
                    label: preset_label(id),
                })
                .collect();
            EqualizerDto {
                preset: eq.preset,
                bands: eq.bands,
                presets: choices,
            }
        });

        let local = state.controller_address.map(address_text);
        let multipoint = state.multipoint.as_ref().map(|mp| {
            let connected_count = mp.devices.iter().filter(|d| d.slot != 0).count();
            let devices = mp
                .devices
                .iter()
                .map(|d| PairedDeviceDto {
                    is_local: local.as_ref() == Some(&d.address),
                    address: d.address.clone(),
                    slot: d.slot,
                    name: if d.name.is_empty() {
                        d.address.clone()
                    } else {
                        d.name.clone()
                    },
                    playing: d.playing,
                    major_class: d.major_class,
                })
                .collect();
            MultipointDto {
                devices,
                connected_count,
                source_switch: state.source_switch,
            }
        });

        let mut switches = BTreeMap::new();
        for (name, switch) in [
            ("dsee", SwitchSetting::Dsee),
            ("speak_to_chat", SwitchSetting::SpeakToChat),
            ("pause_on_removal", SwitchSetting::PauseOnRemoval),
            ("head_gestures", SwitchSetting::HeadGestures),
        ] {
            if let Some(enabled) = switch.read(state) {
                switches.insert(name, enabled);
            }
        }

        let mut settings = BTreeMap::new();
        for (&setting, &(v, s)) in &state.settings {
            let key = match setting {
                Setting::Dsee => "dsee",
                Setting::Speak => "speak",
                Setting::SpeakDetails => "speak_details",
                Setting::WearPause => "wear_pause",
                Setting::HeadGestures => "head_gestures",
                Setting::AutoPower => "auto_power",
                Setting::Upmix => "upmix",
                Setting::Cinema => "cinema",
                Setting::BackgroundMusic => "background_music",
                Setting::NoiseButton => "noise_button",
                Setting::Volume => "volume",
                Setting::Codec => "codec",
                Setting::Playback => "playback",
                Setting::GuidanceVolume => "guidance_volume",
            };
            settings.insert(key, [v, s]);
        }

        let mut general_settings = BTreeMap::new();
        for (&setting, &enabled) in &state.general_settings {
            let key = match setting {
                GeneralSetting::Multipoint => "multipoint",
                GeneralSetting::TouchPanel => "touch_panel",
                GeneralSetting::Sidetone => "sidetone",
            };
            general_settings.insert(key, enabled);
        }

        SnapshotDto {
            connection: self.connection,
            syncing: self.syncing,
            busy: self.busy,
            error: self.error.clone(),
            firmware: state.firmware.clone(),
            headsets,
            battery,
            noise,
            eq,
            multipoint,
            switches,
            settings,
            general_settings,
            listening_available: state.listening_available.clone(),
            power_off: state.power_off,
            preferences: self.preferences.clone(),
        }
    }
}
