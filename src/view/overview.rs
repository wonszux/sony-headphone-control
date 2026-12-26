use super::*;

impl HeadphoneView {
    pub(super) fn overview(&self, cx: &Context<Self>) -> Div {
        let model = self.model.read(cx);
        let mut page = div().v_flex().gap_5();
        if let Some(noise) = model.state.noise {
            let handle = self.model.clone();
            let mut section = div()
                .v_flex()
                .gap_2()
                .child(heading("Noise control", cx))
                .child(h_flex().child(noise_picker(
                    "noise-modes",
                    Some(noise.mode),
                    !model.active_controls(),
                    move |mode, cx| {
                        handle.update(cx, |model, cx| {
                            model.change(Change::Noise(NoiseChange::Mode(mode)), cx)
                        })
                    },
                )));
            if noise.mode == NoiseMode::Ambient {
                section = section.child(self.ambient_controls(noise, cx));
            }
            page = page.child(section);
        } else {
            page = page.child(self.unavailable("Noise control", cx));
        }
        let quick = [
            (SwitchSetting::SpeakToChat, "Speak-to-Chat", "speak"),
            (SwitchSetting::Dsee, "DSEE Extreme", "dsee"),
        ];
        let quick = quick
            .into_iter()
            .filter_map(|(setting, label, id)| {
                let checked = setting.read(&model.state)?;
                Some(self.setting_row(
                    label,
                    "",
                    checked,
                    id,
                    move |checked| Change::Switch(setting, checked),
                    cx,
                ))
            })
            .collect::<Vec<_>>();
        if !quick.is_empty() {
            page = page.child(
                div()
                    .v_flex()
                    .gap_1()
                    .child(heading("Quick settings", cx))
                    .children(quick),
            );
        }
        page.children(self.playback(cx))
    }

    fn ambient_controls(&self, noise: Noise, cx: &Context<Self>) -> Div {
        let enabled = self.model.read(cx).active_controls();
        let mut panel = div().v_flex().pt_2().gap_1();
        if !noise.auto.is_some_and(|(on, _)| on) {
            let level = self.ambient.read(cx).value().start() as u8;
            panel = panel.child(
                h_flex()
                    .gap_3()
                    .child(div().w(rems(7.)).child("Ambient level"))
                    .child(
                        Slider::new(&self.ambient)
                            .accessibility_label("Ambient level")
                            .disabled(!enabled)
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(
                        div()
                            .w_12()
                            .text_right()
                            .child(muted(format!("{level} / 20"), cx)),
                    ),
            );
        }
        panel = panel.child(self.setting_row(
            "Focus on voice",
            "",
            noise.voice,
            "focus-voice",
            |on| Change::Noise(NoiseChange::Voice(on)),
            cx,
        ));
        if let Some((on, sensitivity)) = noise.auto {
            panel = panel.child(self.setting_row(
                "Auto ambient level",
                "",
                on,
                "auto-ambient",
                |on| Change::Noise(NoiseChange::Automatic(on)),
                cx,
            ));
            if on {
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
        panel
    }

    fn playback(&self, cx: &Context<Self>) -> Option<Div> {
        let playback = self
            .model
            .read(cx)
            .state
            .settings
            .get(&Setting::Playback)
            .copied();
        let volume = self
            .model
            .read(cx)
            .state
            .settings
            .get(&Setting::Volume)
            .copied();
        if playback.is_none() && volume.is_none() {
            return None;
        }
        let mut row = h_flex().gap_3().flex_wrap();
        if let Some((status, playing)) = playback {
            let paused = playing != 1;
            row = row.children(
                [
                    (
                        "previous",
                        IconName::SkipBack,
                        "Previous track",
                        PlaybackAction::Previous,
                    ),
                    if paused {
                        ("play", IconName::Play, "Play", PlaybackAction::Play)
                    } else {
                        ("pause", IconName::Pause, "Pause", PlaybackAction::Pause)
                    },
                    (
                        "next",
                        IconName::SkipForward,
                        "Next track",
                        PlaybackAction::Next,
                    ),
                ]
                .map(|(id, icon, label, control)| {
                    Button::new(id)
                        .ghost()
                        .small()
                        .icon(icon)
                        .tooltip(label)
                        .accessibility_label(label)
                        .disabled(status != 0 || !self.model.read(cx).active_controls())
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
                            .disabled(level == 0 || !self.model.read(cx).active_controls())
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
                            .disabled(level >= 30 || !self.model.read(cx).active_controls())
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
}
