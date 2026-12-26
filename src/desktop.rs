use std::time::{Duration, Instant};

use gpui_kit::{
    base::h_flex,
    component::{
        ActiveTheme, Disableable, Sizable, StyledExt,
        button::{Button, ButtonVariants},
        switch::Switch,
    },
    prelude::*,
    *,
};

use crate::{
    model::{Connection, Model},
    protocol::{NoiseChange, SwitchSetting},
    session::Change,
    view::{HeadphoneView, battery_status, muted, noise_picker},
    windows::{self, Action, Anchor, Tray},
};

struct Desktop {
    model: Entity<Model>,
    main: Option<AnyWindowHandle>,
    main_opening: bool,
    last_bounds: Option<WindowBounds>,
    popup: Option<AnyWindowHandle>,
    popup_opening: bool,
    popup_closed: Option<Instant>,
}

impl Global for Desktop {}

pub(crate) fn start(cx: &mut App) {
    let (tray, receiver, error) = match Tray::new() {
        Ok(Some((tray, events))) => (Some(tray), Some(events), None),
        Ok(None) => {
            cx.quit();
            return;
        }
        Err(error) => (
            None,
            None,
            Some(format!("Windows integration is unavailable. {error}")),
        ),
    };
    let model = cx.new(|cx| Model::new(tray, cx));
    if let Some(error) = error {
        model.update(cx, |model, cx| model.report(error, cx));
    }
    cx.set_global(Desktop {
        model,
        main: None,
        main_opening: false,
        last_bounds: None,
        popup: None,
        popup_opening: false,
        popup_closed: None,
    });
    cx.on_window_closed(|cx, id| {
        let desktop = cx.global::<Desktop>();
        if desktop.popup.is_some_and(|handle| handle.window_id() == id) {
            let desktop = cx.global_mut::<Desktop>();
            desktop.popup = None;
            desktop.popup_closed = Some(Instant::now());
        } else if desktop.main.is_some_and(|handle| handle.window_id() == id) {
            let model = desktop.model.read(cx);
            let keep_running =
                model.preferences.close_to_tray && model.tray.as_ref().is_some_and(Tray::available);
            cx.global_mut::<Desktop>().main = None;
            if !keep_running {
                cx.quit();
            }
        }
    })
    .detach();
    if let Some(events) = receiver {
        cx.spawn(async move |cx| {
            while let Ok(action) = events.recv().await {
                cx.update(|cx| dispatch(action, cx));
            }
        })
        .detach();
    }
    let background = std::env::args_os().any(|arg| arg == "--background");
    if !background
        || !cx
            .global::<Desktop>()
            .model
            .read(cx)
            .tray
            .as_ref()
            .is_some_and(Tray::available)
    {
        open_main(cx);
    }
}

fn dispatch(action: Action, cx: &mut App) {
    let model = cx.global::<Desktop>().model.clone();
    match action {
        Action::Flyout(anchor) => {
            if let Some(handle) = cx.global::<Desktop>().popup {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            } else if !cx
                .global::<Desktop>()
                .popup_closed
                .is_some_and(|when| when.elapsed() < Duration::from_millis(150))
            {
                open_flyout(anchor, cx);
            }
        }
        Action::Open => open_main(cx),
        Action::Hide => {
            if let Some(handle) = cx.global_mut::<Desktop>().main.take() {
                let _ = handle.update(cx, |_, window, cx| {
                    cx.global_mut::<Desktop>().last_bounds = Some(window.window_bounds());
                    window.remove_window();
                });
            }
        }
        Action::RestoreTray => model.update(cx, |model, _| {
            if let Some(tray) = &mut model.tray {
                tray.restore();
            }
        }),
        Action::Resume => model.update(cx, Model::resume),
        Action::Noise(mode) => model.update(cx, |model, cx| {
            model.change(Change::Noise(NoiseChange::Mode(mode)), cx)
        }),
    }
}

pub(crate) fn open_main(cx: &mut App) {
    if let Some(popup) = cx.global::<Desktop>().popup {
        let _ = popup.update(cx, |_, window, _| window.remove_window());
    }
    let desktop = cx.global::<Desktop>();
    if desktop.main_opening {
        return;
    }
    if let Some(handle) = desktop.main
        && handle
            .update(cx, |_, window, _| windows::activate(window))
            .is_ok()
    {
        return;
    }
    let desktop = cx.global::<Desktop>();
    let model = desktop.model.clone();
    let bounds = desktop.last_bounds.unwrap_or_else(|| {
        WindowBounds::Windowed(Bounds::centered(None, size(px(710.), px(570.)), cx))
    });
    cx.global_mut::<Desktop>().main_opening = true;
    let window = gpui_kit::open_window(
        WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some("Headphone Control".into()),
                ..Default::default()
            }),
            window_bounds: Some(bounds),
            window_min_size: Some(size(px(520.), px(410.))),
            ..Default::default()
        },
        cx,
        |window, cx| {
            let model = cx.global::<Desktop>().model.clone();
            cx.global_mut::<Desktop>().main = Some(window.window_handle());
            window.on_window_should_close(cx, move |window, cx| {
                let bounds = window.window_bounds();
                cx.global_mut::<Desktop>().last_bounds = Some(bounds);
                true
            });
            cx.new(|cx| HeadphoneView::new(model, window, cx))
        },
    );
    cx.spawn(async move |cx| {
        let result = window.await;
        cx.update(|cx| {
            cx.global_mut::<Desktop>().main_opening = false;
            if let Err(error) = result {
                model.update(cx, |model, cx| {
                    model.report(format!("Couldn’t open the window. {error}"), cx)
                });
                if !model.read(cx).tray.as_ref().is_some_and(Tray::available) {
                    cx.quit();
                }
            }
        });
    })
    .detach();
}

pub(crate) fn show_tray_controls(cx: &mut App) {
    let anchor = cx
        .global::<Desktop>()
        .model
        .read(cx)
        .tray
        .as_ref()
        .and_then(Tray::anchor);
    if let Some(anchor) = anchor {
        open_flyout(anchor, cx);
    }
}

fn open_flyout(anchor: Anchor, cx: &mut App) {
    let desktop = cx.global::<Desktop>();
    if desktop.popup_opening || desktop.popup.is_some() {
        return;
    }
    cx.global_mut::<Desktop>().popup_opening = true;
    let task = gpui_kit::open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(anchor.bounds(328, 152))),
            kind: WindowKind::PopUp,
            titlebar: None,
            is_resizable: false,
            is_minimizable: false,
            ..Default::default()
        },
        cx,
        move |window, cx| {
            let model = cx.global::<Desktop>().model.clone();
            cx.global_mut::<Desktop>().popup = Some(window.window_handle());
            window.set_window_title("Headphone quick controls");
            anchor.place(window);
            window.activate_window();
            cx.new(|cx| Flyout::new(model, window, cx))
        },
    );
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| {
            cx.global_mut::<Desktop>().popup_opening = false;
            if let Err(error) = result {
                let model = cx.global::<Desktop>().model.clone();
                model.update(cx, |model, cx| {
                    model.report(format!("Couldn’t open quick controls. {error}"), cx)
                });
            } else if let Some(handle) = cx.global::<Desktop>().popup {
                let _ = handle.update(cx, |_, window, _| {
                    anchor.place(window);
                    windows::activate(window);
                });
            }
        });
    })
    .detach();
}

struct Flyout {
    model: Entity<Model>,
    focus: FocusHandle,
    _subscriptions: [Subscription; 2],
}

impl Flyout {
    fn new(model: Entity<Model>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Self {
            focus,
            _subscriptions: [
                cx.observe(&model, |_, _, cx| cx.notify()),
                cx.observe_window_activation(window, |_, window, _| {
                    if !window.is_window_active() {
                        window.remove_window();
                    }
                }),
            ],
            model,
        }
    }
}

impl Render for Flyout {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let model = self.model.read(cx);
        let theme = cx.theme();
        let active = model.active_controls();
        let handle = self.model.clone();
        div()
            .id("tray-controls")
            .track_focus(&self.focus)
            .v_flex()
            .justify_between()
            .size_full()
            .bg(theme.popover)
            .text_color(theme.foreground)
            .border_1()
            .border_color(theme.border)
            .px_3()
            .py_3()
            .gap_2()
            .on_key_down(|event, window, cx| {
                if event.keystroke.key == "escape" {
                    window.remove_window();
                    cx.stop_propagation();
                }
            })
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        div()
                            .v_flex()
                            .child(div().font_weight(FontWeight::SEMIBOLD).child("WH-1000XM6"))
                            .child(muted(model.connection.label(), cx)),
                    )
                    .children(
                        model
                            .state
                            .battery
                            .map(|battery| battery_status(battery, cx)),
                    ),
            )
            .child(h_flex().child(noise_picker(
                "tray-noise",
                model.state.noise.map(|noise| noise.mode),
                !active || model.state.noise.is_none(),
                move |mode, cx| {
                    handle.update(cx, |model, cx| {
                        model.change(Change::Noise(NoiseChange::Mode(mode)), cx)
                    })
                },
            )))
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .pt_2()
                    .border_t_1()
                    .border_color(theme.border)
                    .child(
                        h_flex()
                            .children(
                                SwitchSetting::SpeakToChat
                                    .read(&model.state)
                                    .map(|checked| {
                                        let model = self.model.clone();
                                        Switch::new("tray-speak")
                                            .xsmall()
                                            .label("Speak-to-Chat")
                                            .checked(checked)
                                            .disabled(!active)
                                            .on_click(move |checked, _, cx| {
                                                model.update(cx, |model, cx| {
                                                    model.change(
                                                        Change::Switch(
                                                            SwitchSetting::SpeakToChat,
                                                            *checked,
                                                        ),
                                                        cx,
                                                    );
                                                })
                                            })
                                    }),
                            )
                            .when(model.connection == Connection::Offline, |row| {
                                row.child(
                                    Button::new("tray-connect")
                                        .outline()
                                        .small()
                                        .label("Connect")
                                        .disabled(model.headsets.len() != 1)
                                        .on_click(cx.listener(|view, _, _, cx| {
                                            view.model.update(cx, |model, cx| {
                                                if let [headset] = model.headsets.as_slice() {
                                                    model.connect(*headset, cx);
                                                }
                                            })
                                        })),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .child(
                                Button::new("tray-open")
                                    .ghost()
                                    .small()
                                    .label("Open app")
                                    .on_click(|_, _, cx| open_main(cx)),
                            )
                            .child(
                                Button::new("tray-quit")
                                    .ghost()
                                    .small()
                                    .label("Quit")
                                    .on_click(|_, _, cx| cx.quit()),
                            ),
                    ),
            )
    }
}
