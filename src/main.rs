#![cfg_attr(all(not(debug_assertions), not(test)), windows_subsystem = "windows")]

mod bluetooth;
mod desktop;
mod frame;
mod model;
mod preferences;
mod protocol;
mod session;
mod view;
mod windows;

use std::borrow::Cow;

use gpui_kit::{
    assets::{Assets, icon_assets},
    component::{Theme, ThemeRegistry},
    *,
};

icon_assets!(
    HeadphoneIcons,
    [
        AudioLines,
        AudioWaveform,
        BatteryCharging,
        BatteryFull,
        BatteryLow,
        BatteryMedium,
        Bluetooth,
        CircleOff,
        Headphones,
        Laptop,
        MonitorSmartphone,
        Pause,
        Play,
        Power,
        Shield,
        SkipBack,
        SkipForward,
        SlidersVertical,
        Smartphone,
        Speaker,
    ]
);

struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match HeadphoneIcons.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = Assets.list(path)?;
        paths.extend(HeadphoneIcons.list(path)?);
        paths.sort_unstable();
        paths.dedup();
        Ok(paths)
    }
}

fn init_theme(cx: &mut App) {
    let registry = ThemeRegistry::global_mut(cx);
    if registry
        .load_themes_from_str(include_str!("theme.json"))
        .is_ok()
    {
        let light = registry.themes().get("Headphone Control Light").cloned();
        let dark = registry.themes().get("Headphone Control Dark").cloned();
        if let (Some(light), Some(dark)) = (light, dark) {
            Theme::update(cx, |theme| {
                theme.light_theme = light;
                theme.dark_theme = dark;
            });
        }
    }
    Theme::sync_system_appearance(None, cx);
}

fn main() {
    gpui_kit::application()
        .with_quit_mode(QuitMode::Explicit)
        .with_assets(AppAssets)
        .run(|cx| {
            gpui_kit::init(cx);
            init_theme(cx);
            desktop::start(cx);
        });
}
