use gpui_kit::{
    assets::IconName,
    base::h_flex,
    component::{
        ActiveTheme, Disableable, Icon, Sizable, StyledExt, WindowExt,
        alert::Alert,
        button::{Button, ButtonVariant, ButtonVariants},
        menu::{DropdownMenu, PopupMenuItem},
        scroll::ScrollableElement,
        slider::{Slider, SliderEvent, SliderState},
        spinner::Spinner,
        switch::Switch,
        tab::{Tab, TabBar},
    },
    prelude::*,
    *,
};

use crate::{
    bluetooth::{Headset, address_text},
    protocol::{
        CUSTOM_EQ, GeneralSetting, Noise, NoiseChange, NoiseMode, Setting, State, preset_label,
    },
    session::{self, Change, Command, DeviceAction, Event},
};

const TABS: [(&str, IconName); 3] = [
    ("Listening", IconName::AudioLines),
    ("Equalizer", IconName::SlidersVertical),
    ("Devices", IconName::MonitorSmartphone),
];
const FREQUENCIES: [(&str, &str); 10] = [
    ("31", "31 Hz"),
    ("63", "63 Hz"),
    ("125", "125 Hz"),
    ("250", "250 Hz"),
    ("500", "500 Hz"),
    ("1k", "1 kHz"),
    ("2k", "2 kHz"),
    ("4k", "4 kHz"),
    ("8k", "8 kHz"),
    ("16k", "16 kHz"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Connection {
    Searching,
    Offline,
    Connecting,
    Connected,
    Closing,
}

pub(crate) struct HeadphoneView {
    sender: Option<async_channel::Sender<Command>>,
    connection: Connection,
    headsets: Vec<Headset>,
    auto_connect: bool,
    state: State,
    syncing: bool,
    busy: bool,
    error: Option<String>,
    tab: usize,
    ambient: Entity<SliderState>,
    ambient_edit: Option<u8>,
    eq: [Entity<SliderState>; 10],
    eq_edit: Option<[i8; 10]>,
    _subscriptions: Vec<Subscription>,
    event_task: Option<Task<()>>,
}

impl HeadphoneView {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let ambient = cx.new(|_| SliderState::new().min(1.).max(20.).default_value(1.));
        let eq = std::array::from_fn(|_| {
            cx.new(|_| SliderState::new().min(-6.).max(6.).default_value(0.))
        });
        let mut subscriptions = vec![cx.subscribe(&ambient, |view, _, event: &SliderEvent, cx| {
            let SliderEvent::Change(value) = event else {
                return;
            };
            view.ambient_edit = Some(value.start() as u8);
            cx.notify();
        })];
        for (ix, slider) in eq.iter().enumerate() {
            subscriptions.push(
                cx.subscribe(slider, move |view, _, event: &SliderEvent, cx| {
                    let SliderEvent::Change(value) = event else {
                        return;
                    };
                    let bands = view.eq_edit.get_or_insert_with(|| {
                        view.state
                            .eq
                            .as_ref()
                            .and_then(|eq| eq.bands)
                            .unwrap_or_default()
                    });
                    bands[ix] = value.start() as i8;
                    cx.notify();
                }),
            );
        }
        let mut view = Self {
            sender: None,
            connection: Connection::Offline,
            headsets: Vec::new(),
            auto_connect: true,
            state: State::default(),
            syncing: false,
            busy: false,
            error: None,
            tab: 0,
            ambient,
            ambient_edit: None,
            eq,
            eq_edit: None,
            _subscriptions: subscriptions,
            event_task: None,
        };
        view.start(window, cx);
        view
    }

    fn start(&mut self, window: &Window, cx: &mut Context<Self>) {
        match session::start() {
            Ok((sender, events)) => {
                self.sender = Some(sender);
                self.event_task = Some(cx.spawn_in(window, async move |this, cx| {
                    while let Ok(event) = events.recv().await {
                        if this
                            .update_in(cx, |view, window, cx| view.receive(event, window, cx))
                            .is_err()
                        {
                            return;
                        }
                    }
                    let _ = this.update_in(cx, |view, window, cx| {
                        view.sender = None;
                        view.receive(
                            Event::Closed(Some("The Bluetooth worker stopped.".into())),
                            window,
                            cx,
                        );
                    });
                }));
                self.scan(cx);
            }
            Err(error) => {
                self.error = Some(format!("Couldn’t start the Bluetooth worker. {error}"));
                cx.notify();
            }
        }
    }

    fn receive(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::Scanned(headsets) => {
                self.headsets = headsets;
                self.connection = Connection::Offline;
                if std::mem::take(&mut self.auto_connect)
                    && let [headset] = self.headsets.as_slice()
                    && headset.connected
                {
                    self.connect(*headset, cx);
                }
            }
            Event::Ready => {
                self.connection = Connection::Connected;
                self.syncing = true;
            }
            Event::State(state) => {
                if self.ambient_edit.is_none()
                    && self.state.noise != state.noise
                    && let Some(noise) = state.noise
                {
                    self.ambient.update(cx, |slider, cx| {
                        slider.set_value(f32::from(noise.level.max(1)), window, cx)
                    });
                }
                if self.eq_edit.is_none()
                    && self.state.eq != state.eq
                    && let Some(bands) = state.eq.as_ref().and_then(|eq| eq.bands)
                {
                    self.set_eq_sliders(bands, window, cx);
                }
                self.state = state;
                if let Some(noise) = self.state.noise
                    && self.ambient_edit == Some(noise.level)
                {
                    self.ambient_edit = None;
                }
                if self
                    .state
                    .eq
                    .as_ref()
                    .is_some_and(|eq| eq.preset == CUSTOM_EQ && eq.bands == self.eq_edit)
                {
                    self.eq_edit = None;
                }
            }
            Event::Synced => self.syncing = false,
            Event::Finished(error) => {
                self.busy = false;
                self.error = error;
            }
            Event::Closed(error) => {
                self.connection = Connection::Offline;
                self.busy = false;
                self.syncing = false;
                self.state = State::default();
                self.ambient_edit = None;
                self.eq_edit = None;
                self.error = error;
            }
        }
        cx.notify();
    }

    fn send(&mut self, command: Command, cx: &mut Context<Self>) -> bool {
        if self
            .sender
            .as_ref()
            .is_some_and(|sender| sender.try_send(command).is_ok())
        {
            self.error = None;
            cx.notify();
            true
        } else {
            self.error =
                Some("The Bluetooth worker is unavailable. Try refreshing the device list.".into());
            cx.notify();
            false
        }
    }

    fn scan(&mut self, cx: &mut Context<Self>) {
        if self.send(Command::Scan, cx) {
            self.connection = Connection::Searching;
        }
    }

    fn connect(&mut self, headset: Headset, cx: &mut Context<Self>) {
        if self.send(Command::Connect(headset), cx) {
            self.connection = Connection::Connecting;
        }
    }

    fn change(&mut self, change: Change, cx: &mut Context<Self>) {
        if self.active_controls() && self.send(Command::Change(change), cx) {
            self.busy = true;
        }
    }

    fn active_controls(&self) -> bool {
        self.connection == Connection::Connected && !self.busy
    }

    fn set_eq_sliders(&self, bands: [i8; 10], window: &mut Window, cx: &mut App) {
        for (slider, gain) in self.eq.iter().zip(bands) {
            slider.update(cx, |slider, cx| {
                slider.set_value(f32::from(gain), window, cx)
            });
        }
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let status = match self.connection {
            Connection::Searching => "Finding headphones…",
            Connection::Offline => "Disconnected",
            Connection::Connecting => "Connecting…",
            Connection::Connected => "Connected",
            Connection::Closing => "Disconnecting…",
        };
        let online = self.connection == Connection::Connected;
        let status_color = if online {
            theme.success
        } else {
            theme.muted_foreground
        };
        let accent = theme.primary;
        let battery = self.state.battery.map(|battery| {
            let (icon, note) = match (battery.charging, battery.level) {
                (1, _) => (IconName::BatteryCharging, "Charging"),
                (3, _) => (IconName::BatteryFull, "Charged"),
                (_, 0..=19) => (IconName::BatteryLow, "Low battery"),
                (_, 20..=69) => (IconName::BatteryMedium, "Battery"),
                _ => (IconName::BatteryFull, "Battery"),
            };
            h_flex()
                .gap_2()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(Icon::new(icon).small())
                .child(
                    div()
                        .text_color(theme.foreground)
                        .font_weight(FontWeight::MEDIUM)
                        .child(format!("{}%", battery.level)),
                )
                .when(battery.charging == 1, |row| row.child(note))
        });
        let metadata = h_flex()
            .gap_2()
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(div().size_1p5().rounded_full().bg(status_color))
            .child(status)
            .when(!self.state.firmware.is_empty(), |row| {
                row.child("·")
                    .child(format!("Firmware {}", self.state.firmware))
            });
        h_flex()
            .justify_between()
            .gap_4()
            .w_full()
            .px_6()
            .py_5()
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size_11()
                            .rounded_lg()
                            .bg(accent.alpha(0.10))
                            .text_color(accent)
                            .child(Icon::new(IconName::Headphones).size_5()),
                    )
                    .child(
                        div()
                            .v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .text_xl()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("WH-1000XM6"),
                            )
                            .child(metadata),
                    ),
            )
            .child(h_flex().gap_4().children(battery).when(online, |row| {
                row.child(
                    Button::new("close-control")
                        .ghost()
                        .small()
                        .label("Disconnect")
                        .tooltip("Close this app’s control connection")
                        .disabled(self.busy)
                        .on_click(cx.listener(|view, _, _, cx| {
                            if view.send(Command::Close, cx) {
                                view.connection = Connection::Closing;
                            }
                        })),
                )
            }))
    }

    fn offline(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let working = self.connection != Connection::Offline;
        let mut panel = div()
            .v_flex()
            .gap_4()
            .child(heading("Connect your headphones", cx))
            .child(muted(
                if self.headsets.is_empty() {
                    "Pair your WH-1000XM6 in Windows Bluetooth settings, then refresh."
                } else {
                    "Turn on your headphones, then open a control connection."
                },
                cx,
            ));
        if !self.headsets.is_empty() {
            let show_address = self.headsets.len() > 1;
            panel =
                panel.child(
                    div()
                        .v_flex()
                        .rounded_lg()
                        .border_1()
                        .border_color(theme.border)
                        .children(self.headsets.iter().enumerate().map(|(ix, &headset)| {
                            let detail = if show_address {
                                address_text(headset.address)
                            } else if headset.connected {
                                "Connected in Windows".into()
                            } else {
                                "Paired in Windows".into()
                            };
                            h_flex()
                                .justify_between()
                                .gap_3()
                                .px_4()
                                .py_3()
                                .when(ix > 0, |row| {
                                    row.border_t_1().border_color(cx.theme().border)
                                })
                                .child(
                                    h_flex()
                                        .gap_3()
                                        .child(Icon::new(IconName::Bluetooth).small())
                                        .child(
                                            div()
                                                .v_flex()
                                                .gap_1()
                                                .child("WH-1000XM6")
                                                .child(muted(detail, cx)),
                                        ),
                                )
                                .child(
                                    Button::new(("connect-headset", headset.address as usize))
                                        .primary()
                                        .small()
                                        .label("Connect")
                                        .disabled(working)
                                        .on_click(cx.listener(move |view, _, _, cx| {
                                            view.connect(headset, cx)
                                        })),
                                )
                        })),
                );
        }
        panel.child(
            h_flex()
                .gap_2()
                .child(
                    Button::new("scan")
                        .outline()
                        .small()
                        .label("Refresh devices")
                        .icon(IconName::RefreshCw)
                        .disabled(working)
                        .on_click(cx.listener(|view, _, window, cx| {
                            if view.sender.is_none() {
                                view.start(window, cx);
                            } else {
                                view.scan(cx);
                            }
                        })),
                )
                .child(
                    Button::new("windows-bluetooth")
                        .ghost()
                        .small()
                        .label("Windows Bluetooth settings")
                        .on_click(|_, _, cx| cx.open_url("ms-settings:bluetooth")),
                ),
        )
    }

    fn listening(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut content = div().v_flex().gap_6();
        if let Some(noise) = self.state.noise {
            let index = match noise.mode {
                NoiseMode::Cancel => 0,
                NoiseMode::Ambient => 1,
                NoiseMode::Off => 2,
            };
            let description = match noise.mode {
                NoiseMode::Cancel => "Reduce surrounding noise.",
                NoiseMode::Ambient => "Hear your surroundings while wearing the headphones.",
                NoiseMode::Off => "Noise cancelling and Ambient Sound are off.",
            };
            let modes = TabBar::new("noise-modes")
                .segmented()
                .max_w(rems(24.))
                .selected_index(index)
                .children(
                    [
                        Tab::new()
                            .label("Noise cancelling")
                            .prefix(Icon::new(IconName::Shield).small()),
                        Tab::new()
                            .label("Ambient Sound")
                            .prefix(Icon::new(IconName::AudioWaveform).small()),
                        Tab::new()
                            .label("Off")
                            .prefix(Icon::new(IconName::CircleOff).small()),
                    ]
                    .map(|tab| tab.disabled(!self.active_controls())),
                )
                .on_click(cx.listener(move |view, index: &usize, window, cx| {
                    let mode = [NoiseMode::Cancel, NoiseMode::Ambient, NoiseMode::Off][*index];
                    if noise.mode != mode {
                        view.ambient_edit = None;
                        view.ambient.update(cx, |slider, cx| {
                            slider.set_value(f32::from(noise.level.max(1)), window, cx)
                        });
                        view.change(Change::Noise(NoiseChange::Mode(mode)), cx);
                    }
                }));
            let ambient = noise.mode == NoiseMode::Ambient;
            let mut section = div()
                .v_flex()
                .gap_3()
                .child(heading("Noise control", cx))
                .child(modes)
                .child(muted(description, cx));
            if ambient {
                section = section.child(self.ambient_controls(noise, cx));
            }
            content = content.child(section);
        } else {
            content = content.child(self.unavailable("Noise control", cx));
        }

        let mut sound = div().v_flex().gap_1();
        let mut has_sound = false;
        if let Some(&(value, _)) = self.state.settings.get(&Setting::Dsee) {
            has_sound = true;
            sound = sound.child(self.setting_row(
                "DSEE Extreme",
                "Upscale compressed audio",
                value == 1,
                "dsee",
                |next| Change::Setting(Setting::Dsee, u8::from(next), 0),
                cx,
            ));
        }
        if let Some(&(value, _)) = self.state.settings.get(&Setting::Speak) {
            has_sound = true;
            sound = sound.child(self.setting_row(
                "Speak-to-Chat",
                "Pause audio when you start speaking",
                value == 0,
                "speak",
                |next| Change::Setting(Setting::Speak, u8::from(!next), 0),
                cx,
            ));
            if value == 0
                && let Some(&(sensitivity, delay)) = self.state.settings.get(&Setting::SpeakDetails)
            {
                sound = sound.child(self.option_row(
                    "Voice detection",
                    "speak-sensitivity",
                    sensitivity,
                    &[(0, "Automatic"), (1, "High"), (2, "Low")],
                    move |value| Change::Setting(Setting::SpeakDetails, value, delay),
                    cx,
                ));
                sound = sound.child(self.option_row(
                    "Resume audio",
                    "speak-resume",
                    delay,
                    &[
                        (0, "Short delay"),
                        (1, "Medium delay"),
                        (2, "Long delay"),
                        (3, "Manually"),
                    ],
                    move |value| Change::Setting(Setting::SpeakDetails, sensitivity, value),
                    cx,
                ));
            }
        }
        if let Some(&(value, _)) = self.state.settings.get(&Setting::Upmix) {
            has_sound = true;
            sound = sound.child(self.option_row(
                "Spatial upmix",
                "spatial",
                value,
                &[(0, "Off"), (1, "Cinema"), (2, "Game"), (3, "Music")],
                |value| Change::Setting(Setting::Upmix, value, 0),
                cx,
            ));
        } else if let Some(&value) = self.state.settings.get(&Setting::Cinema) {
            has_sound = true;
            sound = sound.child(self.listening_switch(
                "Cinema upmix",
                "Spatial sound for movies",
                value,
                "cinema",
                Setting::Cinema,
                cx,
            ));
        }
        if let Some(&(value, room)) = self.state.settings.get(&Setting::BackgroundMusic) {
            has_sound = true;
            sound = sound.child(self.listening_switch(
                "Background music",
                "Make audio sound like it’s playing around you",
                (value, room),
                "background-music",
                Setting::BackgroundMusic,
                cx,
            ));
            if value == 0 {
                sound = sound.child(self.option_row(
                    "Room size",
                    "background-room",
                    room,
                    &[(0, "Small"), (1, "Medium"), (2, "Large")],
                    |value| Change::Setting(Setting::BackgroundMusic, 0, value),
                    cx,
                ));
            }
        }
        if has_sound {
            content = content.child(
                div()
                    .v_flex()
                    .gap_2()
                    .child(heading("Sound", cx))
                    .child(sound),
            );
        }
        if let Some(playback) = self.playback(cx) {
            content = content.child(playback);
        }
        content
    }

    fn ambient_controls(&self, noise: Noise, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let auto = noise.auto.is_some_and(|(enabled, _)| enabled);
        let level = self.ambient_edit.unwrap_or(noise.level.max(1));
        let mut panel = div()
            .v_flex()
            .gap_3()
            .p_4()
            .border_1()
            .border_color(theme.border)
            .rounded_lg();
        if let Some((enabled, sensitivity)) = noise.auto {
            panel = panel.child(self.setting_row(
                "Auto ambient level",
                "Adjust to the noise around you",
                enabled,
                "auto-ambient",
                |next| Change::Noise(NoiseChange::Automatic(next)),
                cx,
            ));
            if enabled {
                panel = panel.child(self.option_row(
                    "Sensitivity",
                    "ambient-sensitivity",
                    sensitivity,
                    &[(0, "Standard"), (1, "High"), (2, "Low")],
                    |value| Change::Noise(NoiseChange::Sensitivity(value)),
                    cx,
                ));
            }
        }
        if !auto {
            panel = panel.child(
                div()
                    .v_flex()
                    .gap_2()
                    .pb_2()
                    .child(
                        h_flex()
                            .justify_between()
                            .child("Ambient level")
                            .child(muted(format!("{level} / 20"), cx)),
                    )
                    .child(
                        h_flex()
                            .gap_4()
                            .child(
                                Slider::new(&self.ambient)
                                    .flex_1()
                                    .min_w_0()
                                    .accessibility_label("Ambient level")
                                    .disabled(!self.active_controls()),
                            )
                            .child(
                                Button::new("apply-ambient")
                                    .outline()
                                    .small()
                                    .label("Apply")
                                    .disabled(
                                        !self.active_controls() || level == noise.level.max(1),
                                    )
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.change(Change::Noise(NoiseChange::Level(level)), cx);
                                    })),
                            ),
                    ),
            );
        }
        panel.child(self.setting_row(
            "Focus on voice",
            "Let voices through more clearly",
            noise.voice,
            "focus-voice",
            |voice| Change::Noise(NoiseChange::Voice(voice)),
            cx,
        ))
    }

    fn playback(&self, cx: &mut Context<Self>) -> Option<Div> {
        let playback = self.state.settings.get(&Setting::Playback).copied();
        let volume = self.state.settings.get(&Setting::Volume).copied();
        if playback.is_none() && volume.is_none() {
            return None;
        }
        let mut row = h_flex().gap_3().flex_wrap();
        if let Some((status, playing)) = playback {
            let paused = playing != 1;
            row = row.children(
                [
                    ("previous", IconName::SkipBack, "Previous track", 3),
                    if paused {
                        ("play", IconName::Play, "Play", 7)
                    } else {
                        ("pause", IconName::Pause, "Pause", 1)
                    },
                    ("next", IconName::SkipForward, "Next track", 2),
                ]
                .map(|(id, icon, label, control)| {
                    Button::new(id)
                        .ghost()
                        .small()
                        .icon(icon)
                        .tooltip(label)
                        .accessibility_label(label)
                        .disabled(status != 0 || !self.active_controls())
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.change(Change::Playback(control), cx)
                        }))
                }),
            );
        }
        if let Some((level, _)) = volume {
            row = row.child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("quieter")
                            .outline()
                            .small()
                            .icon(IconName::Minus)
                            .tooltip("Lower headset volume")
                            .accessibility_label("Lower headset volume")
                            .disabled(level == 0 || !self.active_controls())
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.change(
                                    Change::Setting(Setting::Volume, level.saturating_sub(1), 0),
                                    cx,
                                )
                            })),
                    )
                    .child(muted(format!("{level} / 30"), cx))
                    .child(
                        Button::new("louder")
                            .outline()
                            .small()
                            .icon(IconName::Plus)
                            .tooltip("Raise headset volume")
                            .accessibility_label("Raise headset volume")
                            .disabled(level >= 30 || !self.active_controls())
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.change(Change::Setting(Setting::Volume, level + 1, 0), cx)
                            })),
                    ),
            );
        }
        Some(
            div()
                .v_flex()
                .gap_2()
                .child(heading("Playback", cx))
                .child(row),
        )
    }

    fn equalizer(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(eq) = &self.state.eq else {
            return self.unavailable("Equalizer", cx);
        };
        let already_custom = eq.preset == CUSTOM_EQ;
        let mut presets = self
            .state
            .presets
            .clone()
            .unwrap_or_else(|| vec![0, 0x30, 0x31, 0x32, 0x33]);
        if !presets.contains(&0) {
            presets.insert(0, 0);
        }
        if !presets.contains(&eq.preset) {
            presets.push(eq.preset);
        }
        presets.retain(|&id| id != CUSTOM_EQ);
        let mut choices = presets
            .into_iter()
            .map(|id| (id, preset_label(id)))
            .collect::<Vec<_>>();
        choices.push((CUSTOM_EQ, "Custom".into()));
        let custom_available = self.eq_edit.or(eq.bands);
        let picker = self.choose(
            "eq-preset",
            eq.preset,
            choices,
            move |id| {
                if id == CUSTOM_EQ {
                    Change::Equalizer {
                        preset: CUSTOM_EQ,
                        bands: Some(custom_available.unwrap_or_default()),
                    }
                } else {
                    Change::Equalizer {
                        preset: id,
                        bands: None,
                    }
                }
            },
            cx,
        );

        let theme = cx.theme();
        let mut panel = div().v_flex().gap_4().child(
            h_flex()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .v_flex()
                        .gap_1()
                        .child(heading("Equalizer", cx))
                        .child(muted("10 bands · −6 to +6 dB", cx)),
                )
                .child(picker),
        );
        if let Some(bands) = custom_available {
            let track_height = if window.viewport_size().height < window.rem_size() * 32. {
                rems(5.25)
            } else {
                rems(8.)
            };
            let graph = h_flex()
                .items_stretch()
                .gap_2()
                .w_full()
                .py_4()
                .px_3()
                .rounded_lg()
                .border_1()
                .border_color(theme.border)
                .bg(theme.muted.alpha(0.28))
                .children(FREQUENCIES.iter().zip(bands).enumerate().map(
                    |(ix, ((label, accessible), gain))| {
                        div()
                            .v_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if gain == 0 {
                                        theme.muted_foreground
                                    } else {
                                        theme.primary
                                    })
                                    .child(if gain == 0 {
                                        "0".into()
                                    } else {
                                        format!("{gain:+}")
                                    }),
                            )
                            .child(
                                Slider::new(&self.eq[ix])
                                    .vertical()
                                    .h(track_height)
                                    .accessibility_label(*accessible)
                                    .disabled(!self.active_controls())
                                    .bg(theme.primary),
                            )
                            .child(muted(*label, cx))
                    },
                ));
            let pending = self
                .eq_edit
                .is_some_and(|draft| !already_custom || Some(draft) != eq.bands);
            panel = panel.child(graph).child(
                h_flex()
                    .gap_2()
                    .justify_between()
                    .child(muted(
                        if pending {
                            "Unsaved custom curve"
                        } else {
                            "Frequency in Hz"
                        },
                        cx,
                    ))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("flat")
                                    .ghost()
                                    .small()
                                    .label("Flatten")
                                    .disabled(!self.active_controls() || bands == [0; 10])
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.eq_edit = Some([0; 10]);
                                        view.set_eq_sliders([0; 10], window, cx);
                                        cx.notify();
                                    })),
                            )
                            .when(self.eq_edit.is_some(), |row| {
                                row.child(
                                    Button::new("discard-eq")
                                        .ghost()
                                        .small()
                                        .label("Discard")
                                        .disabled(!self.active_controls())
                                        .on_click(cx.listener(|view, _, window, cx| {
                                            view.eq_edit = None;
                                            if let Some(bands) =
                                                view.state.eq.as_ref().and_then(|eq| eq.bands)
                                            {
                                                view.set_eq_sliders(bands, window, cx);
                                            }
                                            cx.notify();
                                        })),
                                )
                            })
                            .child(
                                Button::new("apply-eq")
                                    .primary()
                                    .small()
                                    .label("Apply custom")
                                    .disabled(!self.active_controls() || !pending)
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.change(
                                            Change::Equalizer {
                                                preset: CUSTOM_EQ,
                                                bands: Some(bands),
                                            },
                                            cx,
                                        )
                                    })),
                            ),
                    ),
            );
        } else {
            panel = panel.child(muted("This preset doesn’t return band values. You can start a custom curve from flat.", cx))
                .child(h_flex().child(Button::new("edit-flat").outline().small().label("Start from flat")
                    .disabled(!self.active_controls())
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.eq_edit = Some([0; 10]);
                        view.set_eq_sliders([0; 10], window, cx);
                        cx.notify();
                    }))));
        }
        panel
    }

    fn devices(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut panel = div().v_flex().gap_6();
        if let Some(list) = self.state.multipoint.as_ref() {
            let connected = list
                .devices
                .iter()
                .filter(|device| device.slot != 0)
                .count();
            let local = self.state.controller_address.map(address_text);
            let mut section = div().v_flex().gap_2().child(
                h_flex()
                    .justify_between()
                    .child(
                        div()
                            .v_flex()
                            .gap_1()
                            .child(heading("Multipoint", cx))
                            .child(muted(
                                format!("{connected} connected · {} paired", list.devices.len()),
                                cx,
                            )),
                    )
                    .child(
                        Button::new("refresh-multipoint")
                            .ghost()
                            .small()
                            .icon(IconName::RefreshCw)
                            .tooltip("Refresh paired audio devices")
                            .accessibility_label("Refresh paired audio devices")
                            .disabled(!self.active_controls())
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.change(Change::RefreshDevices, cx)
                            })),
                    ),
            );
            for device in &list.devices {
                let name = if device.name.is_empty() {
                    device.address.as_str()
                } else {
                    device.name.as_str()
                };
                let icon = match device.major_class {
                    1 => IconName::Laptop,
                    2 => IconName::Smartphone,
                    4 => IconName::Speaker,
                    _ => IconName::Bluetooth,
                };
                let status = if device.playing {
                    "Audio source"
                } else if device.slot != 0 {
                    "Connected"
                } else {
                    "Paired"
                };
                let connect = device.slot == 0;
                let operation = if connect {
                    DeviceAction::Connect
                } else {
                    DeviceAction::Disconnect
                };
                let is_local = local.as_ref() == Some(&device.address);
                let mut actions = h_flex().gap_2().flex_none();
                if self.state.source_switch && !connect && !device.playing {
                    let address = device.address.clone();
                    actions = actions.child(
                        Button::new(SharedString::from(format!("source-{}", device.address)))
                            .ghost()
                            .small()
                            .label("Use for audio")
                            .disabled(!self.active_controls())
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.change(
                                    Change::Device {
                                        address: address.clone(),
                                        action: DeviceAction::SwitchAudio,
                                    },
                                    cx,
                                )
                            })),
                    );
                }
                if !is_local {
                    let address = device.address.clone();
                    actions = actions.child(
                        Button::new(SharedString::from(format!("link-{}", device.address)))
                            .outline()
                            .small()
                            .label(if connect { "Connect" } else { "Disconnect" })
                            .disabled(!self.active_controls() || (connect && connected >= 2))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.change(
                                    Change::Device {
                                        address: address.clone(),
                                        action: operation,
                                    },
                                    cx,
                                )
                            })),
                    );
                }
                section = section.child(
                    row(cx)
                        .child(
                            h_flex()
                                .gap_3()
                                .min_w_0()
                                .flex_1()
                                .child(Icon::new(icon).small())
                                .child(
                                    div()
                                        .v_flex()
                                        .gap_1()
                                        .min_w_0()
                                        .child(div().truncate().child(name.to_owned()))
                                        .child(muted(
                                            if is_local {
                                                format!("{status} · This PC")
                                            } else {
                                                status.into()
                                            },
                                            cx,
                                        )),
                                ),
                        )
                        .child(actions),
                );
            }
            if list.devices.is_empty() {
                section =
                    section.child(muted("The headphones report no paired audio devices.", cx));
            }
            panel = panel.child(section);
        } else {
            panel = panel.child(self.unavailable("Multipoint", cx));
        }
        let mut device_settings = div().v_flex().gap_1();
        let mut has_settings = false;
        if let Some(&enabled) = self.state.general_settings.get(&GeneralSetting::Multipoint) {
            has_settings = true;
            device_settings = device_settings.child(
                row(cx)
                    .child(
                        div()
                            .v_flex()
                            .gap_1()
                            .child("Connect to two devices")
                            .child(muted(
                                "Keep two audio devices connected to the headphones",
                                cx,
                            )),
                    )
                    .child(
                        Switch::new("multipoint-toggle")
                            .checked(enabled)
                            .disabled(!self.active_controls())
                            .accessibility_label("Connect to two devices")
                            .on_click(cx.listener(|_, next: &bool, window, cx| {
                                let label = if *next {
                                    "Enable Multipoint"
                                } else {
                                    "Disable Multipoint"
                                };
                                Self::confirm(
                                    window,
                                    cx,
                                    label,
                                    "The headphones may reconnect to apply this change.",
                                    Change::General(GeneralSetting::Multipoint, *next),
                                    ButtonVariant::Primary,
                                );
                            })),
                    ),
            );
        }
        for (setting, id, label, detail) in [
            (
                GeneralSetting::TouchPanel,
                "touch-panel",
                "Touch sensor",
                "Enable the controls on the right ear cup",
            ),
            (
                GeneralSetting::Sidetone,
                "sidetone",
                "Hear your voice in calls",
                "Play your own voice through the headphones during calls",
            ),
        ] {
            if let Some(&enabled) = self.state.general_settings.get(&setting) {
                has_settings = true;
                device_settings = device_settings.child(self.setting_row(
                    label,
                    detail,
                    enabled,
                    id,
                    move |next| Change::General(setting, next),
                    cx,
                ));
            }
        }
        for (setting, id, label, detail) in [
            (
                Setting::WearPause,
                "wear-pause",
                "Pause on removal",
                "Pause playback when you take off the headphones",
            ),
            (
                Setting::HeadGestures,
                "gestures",
                "Head gestures",
                "Nod to answer a call or shake your head to decline",
            ),
        ] {
            if let Some(&(value, _)) = self.state.settings.get(&setting) {
                has_settings = true;
                device_settings = device_settings.child(self.setting_row(
                    label,
                    detail,
                    value == 0,
                    id,
                    move |next| Change::Setting(setting, u8::from(!next), 0),
                    cx,
                ));
            }
        }
        if let Some(&(value, fallback)) = self.state.settings.get(&Setting::AutoPower) {
            has_settings = true;
            device_settings = device_settings.child(self.option_row(
                "Automatic power off",
                "auto-power",
                value,
                &[(0x10, "When removed"), (0x11, "Never")],
                move |value| Change::Setting(Setting::AutoPower, value, fallback),
                cx,
            ));
        }
        if let Some(&(value, _)) = self.state.settings.get(&Setting::NoiseButton) {
            has_settings = true;
            device_settings = device_settings.child(self.option_row(
                "Noise control button",
                "noise-button",
                value,
                &[
                    (2, "Noise cancelling / Ambient"),
                    (3, "Noise cancelling / Off"),
                    (4, "Ambient / Off"),
                    (1, "All three modes"),
                ],
                |value| Change::Setting(Setting::NoiseButton, value, 0),
                cx,
            ));
        }
        if let Some(&(value, _)) = self.state.settings.get(&Setting::GuidanceVolume) {
            has_settings = true;
            device_settings = device_settings.child(self.option_row(
                "Voice guidance volume",
                "guidance-volume",
                value,
                &[
                    (0xfe, "−2"),
                    (0xff, "−1"),
                    (0, "Standard"),
                    (1, "+1"),
                    (2, "+2"),
                ],
                |value| Change::Setting(Setting::GuidanceVolume, value, 0),
                cx,
            ));
        }
        if let Some(&(codec, _)) = self.state.settings.get(&Setting::Codec) {
            has_settings = true;
            device_settings = device_settings.child(
                row(cx)
                    .child("Audio codec")
                    .child(muted(codec_label(codec), cx)),
            );
        }
        if self.state.power_off {
            has_settings = true;
            device_settings = device_settings.child(row(cx).child("Headphone power").child(
                Button::new("power-off").outline().small().icon(IconName::Power).label("Power off")
                    .disabled(!self.active_controls())
                    .on_click(cx.listener(|_, _, window, cx| {
                        Self::confirm(window, cx, "Power off",
                            "This ends playback and disconnects the headphones from their audio devices.",
                            Change::PowerOff, ButtonVariant::Danger);
                    }))));
        }
        if has_settings {
            panel = panel.child(
                div()
                    .v_flex()
                    .gap_2()
                    .child(heading("Headphone settings", cx))
                    .child(device_settings),
            );
        }
        panel
    }

    fn confirm(
        window: &mut Window,
        cx: &mut Context<Self>,
        label: &'static str,
        detail: &'static str,
        change: Change,
        variant: ButtonVariant,
    ) {
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            let change = change.clone();
            dialog
                .title(format!("{label}?"))
                .description(detail)
                .ok_text(label)
                .ok_variant(variant)
                .show_cancel(true)
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |view, cx| view.change(change.clone(), cx));
                    true
                })
        });
    }

    fn listening_switch(
        &self,
        label: &'static str,
        detail: &'static str,
        (value, secondary): (u8, u8),
        id: &'static str,
        setting: Setting,
        cx: &mut Context<Self>,
    ) -> Div {
        let checked = value == 0;
        let available = self.state.listening_available.get(&setting.query().kind) == Some(&true);
        let disabled = !(checked || available) || !self.active_controls();
        row(cx)
            .child(div().v_flex().gap_1().min_w_0().child(label).child(muted(
                if !checked && !available {
                    "Unavailable in the current listening mode"
                } else {
                    detail
                },
                cx,
            )))
            .child(
                Switch::new(id)
                    .checked(checked)
                    .accessibility_label(label)
                    .disabled(disabled)
                    .on_click(cx.listener(move |view, next: &bool, _, cx| {
                        view.change(Change::Setting(setting, u8::from(!*next), secondary), cx);
                    })),
            )
    }

    fn setting_row(
        &self,
        label: &'static str,
        detail: &'static str,
        checked: bool,
        id: &'static str,
        change: impl Fn(bool) -> Change + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        row(cx)
            .child(
                div()
                    .v_flex()
                    .gap_1()
                    .min_w_0()
                    .child(label)
                    .child(muted(detail, cx)),
            )
            .child(
                Switch::new(id)
                    .checked(checked)
                    .accessibility_label(label)
                    .disabled(!self.active_controls())
                    .on_click(cx.listener(move |view, checked: &bool, _, cx| {
                        view.change(change(*checked), cx)
                    })),
            )
    }

    fn option_row(
        &self,
        label: &'static str,
        id: &'static str,
        selected: u8,
        choices: &[(u8, &'static str)],
        change: impl Fn(u8) -> Change + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        row(cx)
            .child(label)
            .child(self.choose(id, selected, choices.iter().copied(), change, cx))
    }

    fn choose<S>(
        &self,
        id: &'static str,
        selected: u8,
        choices: impl IntoIterator<Item = (u8, S)>,
        change: impl Fn(u8) -> Change + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement
    where
        S: Into<SharedString>,
    {
        let choices = choices
            .into_iter()
            .map(|(value, label)| (value, label.into()))
            .collect::<Vec<_>>();
        let label = choices
            .iter()
            .find(|(value, _)| *value == selected)
            .map(|(_, label)| label.clone())
            .unwrap_or_else(|| "Other".into());
        let view = cx.weak_entity();
        let change = std::rc::Rc::new(change);
        Button::new(id)
            .outline()
            .small()
            .label(label)
            .icon(IconName::ChevronDown)
            .disabled(!self.active_controls())
            .dropdown_menu(move |mut menu, _, _| {
                for (value, label) in &choices {
                    let value = *value;
                    let view = view.clone();
                    let change = change.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label.clone())
                            .checked(value == selected)
                            .on_click(move |_, _, cx| {
                                if value != selected {
                                    let _ =
                                        view.update(cx, |view, cx| view.change(change(value), cx));
                                }
                            }),
                    );
                }
                menu
            })
            .into_any_element()
    }

    fn unavailable(&self, label: &'static str, cx: &App) -> Div {
        div()
            .v_flex()
            .gap_2()
            .child(heading(label, cx))
            .child(muted(
                if self.syncing {
                    "Reading from the headphones…"
                } else {
                    "The headphones didn’t report this control."
                },
                cx,
            ))
    }
}

impl Render for HeadphoneView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let border = theme.border;
        let background = theme.background;
        let foreground = theme.foreground;
        let connected = self.connection == Connection::Connected;
        let body = if connected {
            match self.tab {
                1 => self.equalizer(window, cx).into_any_element(),
                2 => self.devices(cx).into_any_element(),
                _ => self.listening(cx).into_any_element(),
            }
        } else {
            self.offline(cx).into_any_element()
        };
        let tabs =
            connected.then(|| {
                TabBar::new("main-tabs")
                    .underline()
                    .selected_index(self.tab)
                    .children(TABS.map(|(label, icon)| {
                        Tab::new().label(label).prefix(Icon::new(icon).small())
                    }))
                    .on_click(cx.listener(|view, index: &usize, _, cx| {
                        view.tab = *index;
                        cx.notify();
                    }))
            });
        let footer = if self.busy {
            Some("Updating headphones…")
        } else if self.syncing {
            Some("Reading headset settings…")
        } else if matches!(
            self.connection,
            Connection::Connecting | Connection::Searching | Connection::Closing
        ) {
            Some(match self.connection {
                Connection::Connecting => "Opening the Sony Bluetooth service…",
                Connection::Closing => "Closing the control connection…",
                _ => "Reading Windows Bluetooth devices…",
            })
        } else {
            None
        };

        div()
            .v_flex()
            .size_full()
            .min_h_0()
            .bg(background)
            .text_color(foreground)
            .line_height(relative(1.35))
            .child(self.header(cx))
            .child(
                div()
                    .flex_none()
                    .border_b_1()
                    .border_color(border)
                    .px_5()
                    .children(tabs),
            )
            .child(
                div()
                    .id(("page", if connected { self.tab + 1 } else { 0 }))
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .v_flex()
                            .w_full()
                            .max_w(rems(49.))
                            .mx_auto()
                            .p_6()
                            .gap_4()
                            .children(
                                self.error
                                    .as_ref()
                                    .map(|error| Alert::error("bluetooth-error", error.clone())),
                            )
                            .child(body),
                    )
                    .overflow_y_scrollbar(),
            )
            .children(footer.map(|text| {
                h_flex()
                    .gap_2()
                    .border_t_1()
                    .border_color(border)
                    .px_6()
                    .py_2()
                    .child(Spinner::new().small())
                    .child(muted(text, cx))
            }))
    }
}

fn row(cx: &App) -> Div {
    h_flex()
        .justify_between()
        .gap_4()
        .min_h_10()
        .py_2()
        .border_t_1()
        .border_color(cx.theme().border)
}

fn heading(label: &'static str, cx: &App) -> Div {
    div()
        .text_base()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(cx.theme().foreground)
        .child(label)
}

fn muted(label: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_sm()
        .line_height(relative(1.3))
        .text_color(cx.theme().muted_foreground)
        .child(label.into())
}

fn codec_label(codec: u8) -> &'static str {
    match codec {
        0 => "Negotiating",
        1 => "SBC",
        2 => "AAC",
        0x10 => "LDAC",
        0x20 => "aptX",
        0x21 => "aptX HD",
        0x30 => "LC3",
        _ => "Unknown",
    }
}
