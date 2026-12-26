mod connection;
mod controls;
mod devices;
mod overview;
mod settings;
mod sound;

use std::time::Duration;

use gpui_kit::{
    assets::IconName,
    base::h_flex,
    component::{
        ActiveTheme, Disableable, Icon, Sizable, StyledExt, WindowExt,
        alert::Alert,
        button::{Button, ButtonVariant, ButtonVariants, Toggle, ToggleGroup, ToggleVariants},
        scroll::ScrollableElement,
        slider::{Slider, SliderEvent, SliderState},
        switch::Switch,
        tab::{Tab, TabBar},
    },
    prelude::*,
    *,
};

use crate::{
    bluetooth::address_text,
    model::{Connection, Model},
    protocol::{
        CUSTOM_EQ, GeneralSetting, Noise, NoiseChange, NoiseMode, PlaybackAction, Setting,
        SwitchSetting, preset_label,
    },
    session::{Change, DeviceAction},
};

const PAGES: [&str; 4] = ["Overview", "Sound", "Devices", "Settings"];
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

pub(crate) struct HeadphoneView {
    model: Entity<Model>,
    page: usize,
    ambient: Entity<SliderState>,
    ambient_edit: Option<u8>,
    ambient_task: Option<Task<()>>,
    eq: [Entity<SliderState>; 10],
    eq_edit: Option<[i8; 10]>,
    _subscriptions: Vec<Subscription>,
    minimize_to_tray: bool,
}

impl HeadphoneView {
    pub(crate) fn new(model: Entity<Model>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let minimize_to_tray = model.read(cx).preferences.minimize_to_tray;
        if let Some(tray) = &model.read(cx).tray {
            tray.set_minimize_to_tray(window, minimize_to_tray && tray.available());
        }
        let state = &model.read(cx).state;
        let level = state.noise.map_or(1, |noise| noise.level.max(1));
        let bands = state
            .eq
            .as_ref()
            .and_then(|eq| eq.bands)
            .unwrap_or_default();
        let ambient = cx.new(|_| {
            SliderState::new()
                .min(1.)
                .max(20.)
                .default_value(f32::from(level))
        });
        let eq = bands.map(|gain| {
            cx.new(|_| {
                SliderState::new()
                    .min(-6.)
                    .max(6.)
                    .default_value(f32::from(gain))
            })
        });
        let mut subscriptions = vec![
            cx.observe_in(&model, window, |view, model, window, cx| {
                let model = model.read(cx);
                if view.minimize_to_tray != model.preferences.minimize_to_tray {
                    view.minimize_to_tray = model.preferences.minimize_to_tray;
                    if let Some(tray) = &model.tray {
                        tray.set_minimize_to_tray(
                            window,
                            view.minimize_to_tray && tray.available(),
                        );
                    }
                }
                let state = model.state.clone();
                if model.connection != Connection::Connected {
                    view.eq_edit = None;
                    view.ambient_edit = None;
                    view.ambient_task = None;
                }
                if let Some(noise) = state.noise {
                    if view.ambient_edit == Some(noise.level) {
                        view.ambient_edit = None;
                    }
                    if view.ambient_edit.is_none() && !model.busy {
                        let level = f32::from(noise.level.max(1));
                        if view.ambient.read(cx).value().start() != level {
                            view.ambient
                                .update(cx, |slider, cx| slider.set_value(level, window, cx));
                        }
                    }
                }
                if let Some(eq) = &state.eq {
                    if eq.preset == CUSTOM_EQ && eq.bands == view.eq_edit {
                        view.eq_edit = None;
                    }
                    if view.eq_edit.is_none()
                        && let Some(bands) = eq.bands
                    {
                        view.set_eq_sliders(bands, window, cx);
                    }
                }
                cx.notify();
            }),
            cx.subscribe_in(
                &ambient,
                window,
                |view, _, event: &SliderEvent, _, cx| match event {
                    SliderEvent::Change(value) => {
                        view.ambient_edit = Some(value.start() as u8);
                        view.ambient_task = Some(cx.spawn(async move |this, cx| {
                            cx.background_executor()
                                .timer(Duration::from_millis(220))
                                .await;
                            let _ = this.update(cx, |view, cx| view.commit_ambient(cx));
                        }));
                        cx.notify();
                    }
                    SliderEvent::Release(_) => {
                        view.ambient_task = None;
                        view.commit_ambient(cx);
                    }
                },
            ),
        ];
        for (ix, slider) in eq.iter().enumerate() {
            subscriptions.push(
                cx.subscribe(slider, move |view, _, event: &SliderEvent, cx| {
                    let SliderEvent::Change(value) = event else {
                        return;
                    };
                    let current = view
                        .model
                        .read(cx)
                        .state
                        .eq
                        .as_ref()
                        .and_then(|eq| eq.bands)
                        .unwrap_or_default();
                    view.eq_edit.get_or_insert(current)[ix] = value.start() as i8;
                    cx.notify();
                }),
            );
        }
        Self {
            model,
            page: 0,
            ambient,
            ambient_edit: None,
            ambient_task: None,
            eq,
            eq_edit: None,
            _subscriptions: subscriptions,
            minimize_to_tray,
        }
    }

    fn commit_ambient(&mut self, cx: &mut Context<Self>) {
        if let Some(level) = self.ambient_edit.take() {
            self.change(Change::Noise(NoiseChange::Level(level)), cx);
        }
    }

    fn change(&self, change: Change, cx: &mut Context<Self>) {
        self.model.update(cx, |model, cx| model.change(change, cx));
    }

    fn set_eq_sliders(&self, bands: [i8; 10], window: &mut Window, cx: &mut App) {
        for (slider, gain) in self.eq.iter().zip(bands) {
            let gain = f32::from(gain);
            if slider.read(cx).value().start() != gain {
                slider.update(cx, |slider, cx| slider.set_value(gain, window, cx));
            }
        }
    }

    fn header(&self, cx: &Context<Self>) -> Div {
        let model = self.model.read(cx);
        let theme = cx.theme();
        let connected = model.connection == Connection::Connected;
        let can_disconnect = matches!(
            model.connection,
            Connection::Connected | Connection::Connecting | Connection::Reconnecting
        );
        let status_color = if connected {
            theme.success
        } else {
            theme.muted_foreground
        };
        let status = h_flex()
            .gap_1p5()
            .child(div().size_1p5().rounded_full().bg(status_color))
            .child(muted(model.connection.label(), cx));
        h_flex()
            .w_full()
            .max_w(rems(51.))
            .mx_auto()
            .justify_between()
            .gap_4()
            .px_5()
            .py_4()
            .child(
                h_flex()
                    .gap_3()
                    .child(Icon::new(IconName::Headphones).size_5())
                    .child(
                        div()
                            .v_flex()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("WH-1000XM6"),
                            )
                            .child(status),
                    ),
            )
            .child(
                h_flex()
                    .gap_3()
                    .children(
                        model
                            .state
                            .battery
                            .map(|battery| battery_status(battery, cx)),
                    )
                    .when(can_disconnect, |row| {
                        row.child(
                            Button::new("close-control")
                                .ghost()
                                .small()
                                .label(if connected { "Disconnect" } else { "Cancel" })
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.model.update(cx, Model::disconnect)
                                })),
                        )
                    }),
            )
    }
}

impl Render for HeadphoneView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let model = self.model.read(cx);
        let connected = model.connection == Connection::Connected;
        let body = match self.page {
            3 => self.settings(cx).into_any_element(),
            _ if !connected => self.offline(cx).into_any_element(),
            1 => self.sound(window, cx).into_any_element(),
            2 => self.devices(cx).into_any_element(),
            _ => self.overview(cx).into_any_element(),
        };
        div()
            .v_flex()
            .size_full()
            .min_h_0()
            .bg(theme.background)
            .text_color(theme.foreground)
            .line_height(relative(1.35))
            .child(self.header(cx))
            .child(
                div()
                    .flex_none()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .w_full()
                            .max_w(rems(51.))
                            .mx_auto()
                            .px_5()
                            .child(
                                TabBar::new("main-tabs")
                                    .underline()
                                    .selected_index(self.page)
                                    .children(PAGES.map(|label| Tab::new().label(label)))
                                    .on_click(cx.listener(|view, page: &usize, _, cx| {
                                        view.page = *page;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .id(("page", self.page))
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .v_flex()
                            .w_full()
                            .max_w(rems(51.))
                            .mx_auto()
                            .p_5()
                            .gap_3()
                            .children(
                                model
                                    .error
                                    .as_ref()
                                    .map(|error| Alert::error("app-error", error.clone())),
                            )
                            .child(body),
                    )
                    .overflow_y_scrollbar(),
            )
    }
}

pub(crate) fn noise_picker(
    id: &'static str,
    current: Option<NoiseMode>,
    disabled: bool,
    change: impl Fn(NoiseMode, &mut App) + 'static,
) -> ToggleGroup {
    let modes = [NoiseMode::Cancel, NoiseMode::Ambient, NoiseMode::Off];
    ToggleGroup::new(id)
        .single()
        .segmented()
        .outline()
        .small()
        .disabled(disabled)
        .accessibility_label("Noise control")
        .children(
            [("anc", "ANC"), ("ambient", "Ambient Sound"), ("off", "Off")]
                .into_iter()
                .zip(modes)
                .map(|((id, label), mode)| {
                    Toggle::new(id)
                        .label(label)
                        .checked(current == Some(mode))
                        .px_3()
                }),
        )
        .on_click(move |checks, _, cx| {
            if let Some(index) = checks.iter().position(|&checked| checked) {
                change(modes[index], cx);
            }
        })
}

pub(crate) fn battery_status(battery: crate::protocol::Battery, cx: &App) -> Div {
    let icon = match (battery.charging, battery.level) {
        (1, _) => IconName::BatteryCharging,
        (3, _) | (_, 70..=100) => IconName::BatteryFull,
        (_, 0..=19) => IconName::BatteryLow,
        _ => IconName::BatteryMedium,
    };
    h_flex()
        .gap_1p5()
        .child(Icon::new(icon).small())
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .child(format!("{}%", battery.level)),
        )
        .when(battery.charging == 1, |row| {
            row.child(muted("Charging", cx))
        })
}

fn row(_cx: &App) -> Div {
    h_flex().justify_between().gap_4().min_h_9().py_1p5()
}

fn heading(label: &'static str, cx: &App) -> Div {
    div()
        .text_base()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(cx.theme().foreground)
        .child(label)
}

pub(crate) fn muted(label: impl Into<SharedString>, cx: &App) -> Div {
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
