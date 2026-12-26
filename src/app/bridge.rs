//! Minimal C ABI bridge for the WinUI 3 host.
//! Pattern adapted from Sonago (MIT License). See NOTICE.

use std::{
    collections::BTreeMap,
    ffi::{CStr, CString, c_char},
    panic::{AssertUnwindSafe, catch_unwind},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{App, Connection, Wake, set_wake, start, stop, with_app};
use crate::{
    Result,
    bluetooth::address_text,
    preferences::Preferences,
    protocol::{
        Battery, GeneralSetting, NoiseChange, NoiseMode, PlaybackAction, Setting, SwitchSetting,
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
        #[serde(default)]
        address: Option<u64>,
    },
    Disconnect,
    SetNoiseMode {
        mode: NoiseMode,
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
        setting: SwitchSetting,
        enabled: bool,
    },
    SetSetting {
        setting: Setting,
        value: u8,
        #[serde(default)]
        secondary: u8,
    },
    SetGeneral {
        setting: GeneralSetting,
        enabled: bool,
    },
    Playback {
        control: PlaybackAction,
    },
    DeviceAction {
        address: String,
        operation: DeviceAction,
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
}

#[derive(Serialize)]
struct HeadsetDto {
    address: u64,
    address_text: String,
    connected: bool,
}

#[derive(Serialize)]
struct NoiseDto {
    mode: NoiseMode,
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
    battery: Option<Battery>,
    noise: Option<NoiseDto>,
    eq: Option<EqualizerDto>,
    multipoint: Option<MultipointDto>,
    switches: BTreeMap<SwitchSetting, bool>,
    settings: BTreeMap<Setting, [u8; 2]>,
    general_settings: BTreeMap<GeneralSetting, bool>,
    listening_available: BTreeMap<u8, bool>,
    power_off: bool,
    preferences: Preferences,
}

#[derive(Serialize)]
struct DrainDto {
    actions: Vec<&'static str>,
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
    let bytes = serde_json::to_vec(&reply)
        .unwrap_or_else(|_| br#"{"value":null,"error":"Core serialization failed."}"#.to_vec());
    CString::new(bytes)
        .unwrap_or_else(|_| c"{\"value\":null,\"error\":\"Core response contained NUL.\"}".into())
        .into_raw()
}

fn ffi_reply(action: impl FnOnce() -> Result<Value>) -> *mut c_char {
    match catch_unwind(AssertUnwindSafe(action)) {
        Ok(result) => reply(result),
        Err(_) => reply(Err("Internal error in Headphone Control core.".into())),
    }
}

// Host calls xm6_start, xm6_set_wake, xm6_invoke, and xm6_stop exclusively on the UI/STA thread.
#[unsafe(no_mangle)]
extern "C" fn xm6_start(wake: Option<Wake>) -> *mut c_char {
    ffi_reply(|| {
        let wake = wake.ok_or("A dispatcher wake callback is required.")?;
        value(start(Some(wake))?)
    })
}

#[unsafe(no_mangle)]
extern "C" fn xm6_set_wake(wake: Option<Wake>) -> *mut c_char {
    ffi_reply(|| {
        set_wake(wake)?;
        value(())
    })
}

#[unsafe(no_mangle)]
extern "C" fn xm6_invoke(command: *const c_char) -> *mut c_char {
    ffi_reply(|| {
        if command.is_null() {
            return Err("A command is required.".into());
        }
        let command = unsafe { CStr::from_ptr(command) };
        let command = serde_json::from_slice(command.to_bytes())?;
        with_app(|app| app.invoke(command))
    })
}

#[unsafe(no_mangle)]
extern "C" fn xm6_free(pointer: *mut c_char) {
    if !pointer.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            drop(unsafe { CString::from_raw(pointer) });
        }));
    }
}

#[unsafe(no_mangle)]
extern "C" fn xm6_stop() {
    let _ = catch_unwind(AssertUnwindSafe(stop));
}

impl App {
    fn invoke(&mut self, command: Command) -> Result<Value> {
        match command {
            Command::Drain => {
                let mut actions = Vec::new();
                let state_changed = self.drain(&mut actions);
                value(DrainDto {
                    actions,
                    state_changed,
                })
            }
            Command::Snapshot => value(self.snapshot()),
            Command::Scan => {
                self.scan();
                value(())
            }
            Command::Connect { address } => {
                if let Some(headset) = self.resolve_connect_target(address) {
                    self.connect(headset);
                }
                value(())
            }
            Command::Disconnect => {
                self.disconnect();
                value(())
            }
            Command::SetNoiseMode { mode } => {
                self.change(Change::Noise(NoiseChange::Mode(mode)));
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
                self.change(Change::Switch(setting, enabled));
                value(())
            }
            Command::SetSetting {
                setting,
                value: v,
                secondary,
            } => {
                self.change(Change::Setting(setting, v, secondary));
                value(())
            }
            Command::SetGeneral { setting, enabled } => {
                self.change(Change::General(setting, enabled));
                value(())
            }
            Command::Playback { control } => {
                self.change(Change::Playback(control));
                value(())
            }
            Command::DeviceAction { address, operation } => {
                self.change(Change::Device {
                    address,
                    action: operation,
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

        let noise = state.noise.map(|n| NoiseDto {
            mode: n.mode,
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

        let switches = [
            SwitchSetting::Dsee,
            SwitchSetting::SpeakToChat,
            SwitchSetting::PauseOnRemoval,
            SwitchSetting::HeadGestures,
        ]
        .into_iter()
        .filter_map(|switch| switch.read(state).map(|enabled| (switch, enabled)))
        .collect();

        let settings = state
            .settings
            .iter()
            .map(|(&setting, &(v, s))| (setting, [v, s]))
            .collect();

        SnapshotDto {
            connection: self.connection,
            syncing: self.syncing,
            busy: self.busy,
            error: self.error.clone(),
            firmware: state.firmware.clone(),
            headsets,
            battery: state.battery,
            noise,
            eq,
            multipoint,
            switches,
            settings,
            general_settings: state.general_settings.clone(),
            listening_available: state.listening_available.clone(),
            power_off: state.power_off,
            preferences: self.preferences.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserializes_bridge_commands_matching_ui_contract() {
        let samples = [
            r#"{"action":"drain"}"#,
            r#"{"action":"snapshot"}"#,
            r#"{"action":"connect"}"#,
            r#"{"action":"connect","address":123456}"#,
            r#"{"action":"set_noise_mode","mode":"cancel"}"#,
            r#"{"action":"set_ambient_level","level":15}"#,
            r#"{"action":"set_switch","setting":"speak_to_chat","enabled":true}"#,
            r#"{"action":"set_setting","setting":"background_music","value":0,"secondary":2}"#,
            r#"{"action":"set_general","setting":"multipoint","enabled":false}"#,
            r#"{"action":"playback","control":"play"}"#,
            r#"{"action":"device_action","address":"00:11:22:33:44:55","operation":"switch_audio"}"#,
            r#"{"action":"place_flyout","width":360,"height":240}"#,
        ];
        for json in samples {
            let parsed: std::result::Result<Command, _> = serde_json::from_str(json);
            assert!(parsed.is_ok(), "failed to parse command: {json}");
        }
    }

    #[test]
    fn serializes_setting_map_keys_in_snake_case() {
        let mut settings = BTreeMap::new();
        settings.insert(Setting::SpeakDetails, [1u8, 2]);
        settings.insert(Setting::GuidanceVolume, [255, 0]);
        let mut switches = BTreeMap::new();
        switches.insert(SwitchSetting::SpeakToChat, true);
        let mut general = BTreeMap::new();
        general.insert(GeneralSetting::TouchPanel, false);

        let json = serde_json::to_value(serde_json::json!({
            "settings": settings,
            "switches": switches,
            "general_settings": general,
        }))
        .unwrap();
        assert_eq!(json["settings"]["speak_details"], serde_json::json!([1, 2]));
        assert_eq!(
            json["settings"]["guidance_volume"],
            serde_json::json!([255, 0])
        );
        assert_eq!(json["switches"]["speak_to_chat"], true);
        assert_eq!(json["general_settings"]["touch_panel"], false);
    }

    #[test]
    fn ffi_reply_catches_panics_instead_of_unwinding() {
        let ptr = ffi_reply(|| panic!("boom"));
        assert!(!ptr.is_null());
        let text = unsafe { CStr::from_ptr(ptr) }.to_str().unwrap().to_owned();
        xm6_free(ptr);
        let parsed: Value = serde_json::from_str(&text).unwrap();
        assert!(parsed["error"].as_str().is_some());
    }
}
