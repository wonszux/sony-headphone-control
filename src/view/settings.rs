use super::controls::picker;
use super::*;
use crate::preferences::{Preferences, Shortcut};

impl HeadphoneView {
    pub(super) fn settings(&self, cx: &Context<Self>) -> Div {
        let model = self.model.read(cx);
        let prefs = &model.preferences;
        let tray = model.tray.as_ref().is_some_and(|tray| tray.available());
        let background = div()
            .v_flex()
            .gap_1()
            .child(
                h_flex()
                    .justify_between()
                    .child(heading("Background", cx))
                    .child(
                        Button::new("tray-preview")
                            .ghost()
                            .small()
                            .label("Open tray controls")
                            .disabled(!tray)
                            .on_click(|_, _, cx| crate::desktop::show_tray_controls(cx)),
                    ),
            )
            .child(self.preference_switch(
                "Close to tray",
                "Keep the control connection when the main window closes",
                "pref-close",
                prefs.close_to_tray,
                |p, value| p.close_to_tray = value,
                cx,
            ))
            .child(self.preference_switch(
                "Minimize to tray",
                "",
                "pref-minimize",
                prefs.minimize_to_tray,
                |p, value| p.minimize_to_tray = value,
                cx,
            ))
            .child(self.preference_switch(
                "Launch at Windows startup",
                "Start in the notification area",
                "pref-startup",
                prefs.startup,
                |p, value| p.startup = value,
                cx,
            ));

        let shortcuts = div()
            .v_flex()
            .gap_1()
            .child(heading("Global shortcuts", cx))
            .children(
                ["Noise cancelling", "Ambient Sound", "Noise control off"]
                    .into_iter()
                    .enumerate()
                    .map(|(index, title)| {
                        let id = ["shortcut-anc", "shortcut-ambient", "shortcut-off"][index];
                        let choice = Shortcut::OPTIONS
                            .iter()
                            .position(|&(option, _)| option == prefs.shortcuts[index])
                            .unwrap_or(0) as u8;
                        let model = self.model.clone();
                        row(cx).child(title).child(picker(
                            id,
                            title,
                            choice,
                            Shortcut::OPTIONS
                                .into_iter()
                                .enumerate()
                                .map(|(ix, (_, name))| (ix as u8, name)),
                            !tray,
                            move |value, cx| {
                                model.update(cx, |model, cx| {
                                    model.edit_preferences(
                                        |prefs| {
                                            prefs.shortcuts[index] =
                                                Shortcut::OPTIONS[usize::from(value)].0;
                                        },
                                        cx,
                                    )
                                });
                            },
                        ))
                    }),
            );

        let alerts = div()
            .v_flex()
            .gap_1()
            .child(heading("Battery notifications", cx))
            .children(
                ["First alert", "Second alert", "Third alert"]
                    .into_iter()
                    .enumerate()
                    .map(|(index, title)| {
                        let id = ["battery-first", "battery-second", "battery-third"][index];
                        let value = prefs.low_battery[index];
                        let model = self.model.clone();
                        row(cx).child(title).child(picker(
                            id,
                            title,
                            value,
                            std::iter::once((0, "Disabled".into())).chain(
                                (5..=50)
                                    .step_by(5)
                                    .map(|level| (level, format!("{level}%"))),
                            ),
                            !tray,
                            move |value, cx| {
                                model.update(cx, |model, cx| {
                                    model.edit_preferences(
                                        |prefs| prefs.low_battery[index] = value,
                                        cx,
                                    );
                                })
                            },
                        ))
                    }),
            )
            .child(self.preference_switch(
                "Play notification sounds",
                "",
                "battery-sound",
                prefs.notification_sound,
                |p, value| p.notification_sound = value,
                cx,
            ))
            .child(self.preference_switch(
                "Notify when fully charged",
                "",
                "battery-full",
                prefs.full_charge,
                |p, value| p.full_charge = value,
                cx,
            ));
        div()
            .v_flex()
            .gap_5()
            .when(!tray, |view| {
                view.child(muted("Windows notification area is unavailable.", cx))
            })
            .child(background)
            .child(shortcuts)
            .child(alerts)
            .child(
                h_flex().child(
                    Button::new("quit")
                        .outline()
                        .small()
                        .label("Quit Headphone Control")
                        .on_click(|_, _, cx| cx.quit()),
                ),
            )
    }

    fn preference_switch(
        &self,
        label: &'static str,
        detail: &'static str,
        id: &'static str,
        checked: bool,
        edit: fn(&mut Preferences, bool),
        cx: &Context<Self>,
    ) -> Div {
        let model = self.model.clone();
        row(cx)
            .child(
                div()
                    .v_flex()
                    .gap_0p5()
                    .child(label)
                    .when(!detail.is_empty(), |row| row.child(muted(detail, cx))),
            )
            .child(
                Switch::new(id)
                    .checked(checked)
                    .disabled(
                        !model
                            .read(cx)
                            .tray
                            .as_ref()
                            .is_some_and(|tray| tray.available()),
                    )
                    .accessibility_label(label)
                    .on_click(move |value, _, cx| {
                        model.update(cx, |model, cx| {
                            model.edit_preferences(|prefs| edit(prefs, *value), cx);
                        })
                    }),
            )
    }
}
