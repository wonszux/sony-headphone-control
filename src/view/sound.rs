use super::*;

impl HeadphoneView {
    pub(super) fn sound(&self, window: &Window, cx: &Context<Self>) -> Div {
        div()
            .v_flex()
            .gap_5()
            .child(self.equalizer(window, cx))
            .children(self.effects(cx).map(|effects| {
                div()
                    .v_flex()
                    .gap_2()
                    .child(heading("Listening effects", cx))
                    .child(effects)
            }))
    }

    fn equalizer(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let Some(eq) = &self.model.read(cx).state.eq else {
            return self.unavailable("Equalizer", cx);
        };
        let already_custom = eq.preset == CUSTOM_EQ;
        let mut presets = self
            .model
            .read(cx)
            .state
            .presets
            .clone()
            .unwrap_or_default();
        if !presets.contains(&eq.preset) {
            presets.insert(0, eq.preset);
        }
        let choices = presets
            .into_iter()
            .filter(|&id| id != CUSTOM_EQ || id == eq.preset)
            .map(|id| (id, preset_label(id)))
            .collect::<Vec<_>>();
        let custom_available = self.eq_edit.or(eq.bands);
        let picker = self.choose(
            "eq-preset",
            eq.preset,
            choices,
            |preset| Change::Equalizer {
                preset,
                bands: None,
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
                        .child(muted("10 bands · ±6 dB", cx)),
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
                                    .disabled(!self.model.read(cx).active_controls())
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
                            "Unapplied curve"
                        } else {
                            "Gain in dB"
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
                                    .disabled(
                                        !self.model.read(cx).active_controls() || bands == [0; 10],
                                    )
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
                                        .disabled(!self.model.read(cx).active_controls())
                                        .on_click(cx.listener(|view, _, window, cx| {
                                            view.eq_edit = None;
                                            if let Some(bands) = view
                                                .model
                                                .read(cx)
                                                .state
                                                .eq
                                                .as_ref()
                                                .and_then(|eq| eq.bands)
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
                                    .label("Apply curve")
                                    .disabled(!self.model.read(cx).active_controls() || !pending)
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
                    .disabled(!self.model.read(cx).active_controls())
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.eq_edit = Some([0; 10]);
                        view.set_eq_sliders([0; 10], window, cx);
                        cx.notify();
                    }))));
        }
        panel
    }

    fn effects(&self, cx: &Context<Self>) -> Option<Div> {
        let mut sound = div().v_flex().gap_1();
        let mut has_sound = false;
        if let Some(&(0, _)) = self.model.read(cx).state.settings.get(&Setting::Speak)
            && let Some(&(sensitivity, delay)) = self
                .model
                .read(cx)
                .state
                .settings
                .get(&Setting::SpeakDetails)
        {
            has_sound = true;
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
        if let Some(&(value, _)) = self.model.read(cx).state.settings.get(&Setting::Upmix) {
            has_sound = true;
            sound = sound.child(self.option_row(
                "Spatial upmix",
                "spatial",
                value,
                &[(0, "Off"), (1, "Cinema"), (2, "Game"), (3, "Music")],
                |value| Change::Setting(Setting::Upmix, value, 0),
                cx,
            ));
        } else if let Some(&value) = self.model.read(cx).state.settings.get(&Setting::Cinema) {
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
        if let Some(&(value, room)) = self
            .model
            .read(cx)
            .state
            .settings
            .get(&Setting::BackgroundMusic)
        {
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
        has_sound.then_some(sound)
    }
}
