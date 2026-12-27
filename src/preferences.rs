use std::{fs, io, path::PathBuf};

use serde::{Deserialize, Deserializer, Serialize};

use crate::protocol::Battery;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct Preferences {
    pub(crate) close_to_tray: bool,
    pub(crate) minimize_to_tray: bool,
    pub(crate) startup: bool,
    pub(crate) preferred_headset: Option<u64>,
    #[serde(deserialize_with = "deserialize_shortcuts")]
    pub(crate) shortcuts: [String; 3],
    pub(crate) low_battery: [u8; 3],
    pub(crate) notification_sound: bool,
    pub(crate) full_charge: bool,
    pub(crate) theme: ThemePreference,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            close_to_tray: true,
            minimize_to_tray: false,
            startup: false,
            preferred_headset: None,
            shortcuts: [String::new(), String::new(), String::new()],
            low_battery: [20, 10, 5],
            notification_sound: false,
            full_charge: false,
            theme: ThemePreference::System,
        }
    }
}

fn migrate_shortcut(raw: String) -> String {
    match raw.trim() {
        "" | "Disabled" => String::new(),
        "ControlAlt1" => "Ctrl+Alt+1".into(),
        "ControlAlt2" => "Ctrl+Alt+2".into(),
        "ControlAlt3" => "Ctrl+Alt+3".into(),
        "ControlShiftF9" => "Ctrl+Shift+F9".into(),
        "ControlShiftF10" => "Ctrl+Shift+F10".into(),
        "ControlShiftF11" => "Ctrl+Shift+F11".into(),
        other => other.into(),
    }
}

fn deserialize_shortcuts<'de, D>(deserializer: D) -> Result<[String; 3], D::Error>
where
    D: Deserializer<'de>,
{
    let raw = <[String; 3]>::deserialize(deserializer)?;
    Ok(raw.map(migrate_shortcut))
}

fn path() -> io::Result<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(|base| {
            PathBuf::from(base)
                .join("Headphone Control")
                .join("settings.json")
        })
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Local AppData is unavailable"))
}

impl Preferences {
    pub(crate) fn load() -> io::Result<Self> {
        match fs::read(path()?) {
            Ok(data) => {
                let slice = data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&data);
                serde_json::from_slice::<Self>(slice)
                    .map(|mut settings| {
                        settings.low_battery = settings.low_battery.map(|value| value.min(50));
                        settings
                    })
                    .map_err(io::Error::other)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn save(&self) -> io::Result<()> {
        let destination = path()?;
        if let Some(directory) = destination.parent() {
            fs::create_dir_all(directory)?;
        }
        let temporary = destination.with_extension("tmp");
        fs::write(&temporary, serde_json::to_vec_pretty(self)?)?;
        crate::tray::replace_file(&temporary, &destination)
    }
}

#[derive(Default)]
pub(crate) struct BatteryAlerts {
    lowest_alert: Option<u8>,
    last: Option<Battery>,
    saw_charge: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum BatteryAlert {
    Low(u8),
    Full,
}

impl BatteryAlerts {
    pub(crate) fn update(
        &mut self,
        battery: Battery,
        preferences: &Preferences,
    ) -> Option<BatteryAlert> {
        let previous = self.last.replace(battery);
        match battery.charging {
            Battery::CHARGING => {
                self.saw_charge = true;
                if self.lowest_alert.is_some_and(|level| battery.level > level) {
                    self.lowest_alert = None;
                }
                return None;
            }
            Battery::FULL => {
                self.lowest_alert = None;
                return (std::mem::take(&mut self.saw_charge)
                    && preferences.full_charge
                    && battery.level == 100)
                    .then_some(BatteryAlert::Full);
            }
            Battery::DISCHARGING => self.saw_charge = false,
            _ => return None,
        }
        // A rise also covers charging while the computer could not read the headset.
        if previous.is_some_and(|last| battery.level > last.level)
            && self.lowest_alert.is_some_and(|level| battery.level > level)
        {
            self.lowest_alert = None;
        }
        let threshold = preferences
            .low_battery
            .into_iter()
            .filter(|&level| level > 0 && battery.level <= level)
            .min()?;
        if self.lowest_alert.is_some_and(|level| level <= threshold) {
            return None;
        }
        self.lowest_alert = Some(threshold);
        Some(BatteryAlert::Low(battery.level))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_crossed_threshold_once_and_rearms_after_charge() {
        let settings = Preferences::default();
        let mut alerts = BatteryAlerts::default();
        let battery = |level, charging| Battery { level, charging };
        assert_eq!(alerts.update(battery(24, 0), &settings), None);
        assert_eq!(
            alerts.update(battery(8, 0), &settings),
            Some(BatteryAlert::Low(8))
        );
        assert_eq!(alerts.update(battery(8, 0), &settings), None);
        assert_eq!(alerts.update(battery(7, 0), &settings), None);
        assert_eq!(
            alerts.update(battery(5, 0), &settings),
            Some(BatteryAlert::Low(5))
        );
        assert_eq!(alerts.update(battery(5, 1), &settings), None);
        assert_eq!(alerts.update(battery(5, 0), &settings), None);
        assert_eq!(alerts.update(battery(32, 1), &settings), None);
        assert_eq!(
            alerts.update(battery(19, 0), &settings),
            Some(BatteryAlert::Low(19))
        );
    }

    #[test]
    fn full_charge_needs_an_observed_charging_cycle() {
        let settings = Preferences {
            full_charge: true,
            ..Preferences::default()
        };
        let mut alerts = BatteryAlerts::default();
        let full = Battery {
            level: 100,
            charging: 3,
        };
        assert_eq!(alerts.update(full, &settings), None);
        alerts.update(
            Battery {
                level: 98,
                charging: 1,
            },
            &settings,
        );
        assert_eq!(
            alerts.update(
                Battery {
                    level: 100,
                    charging: 1
                },
                &settings
            ),
            None
        );
        assert_eq!(alerts.update(full, &settings), Some(BatteryAlert::Full));
        assert_eq!(alerts.update(full, &settings), None);
    }

    #[test]
    fn migrates_legacy_shortcut_enum_names() {
        let json = r#"{"shortcuts":["ControlAlt1","Disabled","ControlShiftF11"]}"#;
        let prefs: Preferences = serde_json::from_str(json).unwrap();
        assert_eq!(prefs.shortcuts, ["Ctrl+Alt+1", "", "Ctrl+Shift+F11"]);
    }
}
