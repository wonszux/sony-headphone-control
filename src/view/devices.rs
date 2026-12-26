use super::*;

impl HeadphoneView {
    pub(super) fn devices(&self, cx: &Context<Self>) -> impl IntoElement {
        let mut panel = div().v_flex().gap_6();
        if let Some(list) = self.model.read(cx).state.multipoint.as_ref() {
            let connected = list
                .devices
                .iter()
                .filter(|device| device.slot != 0)
                .count();
            let local = self
                .model
                .read(cx)
                .state
                .controller_address
                .map(address_text);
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
                            .disabled(!self.model.read(cx).active_controls())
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
                if self.model.read(cx).state.source_switch && !connect && !device.playing {
                    let address = device.address.clone();
                    actions = actions.child(
                        Button::new(SharedString::from(format!("source-{}", device.address)))
                            .ghost()
                            .small()
                            .label("Use for audio")
                            .disabled(!self.model.read(cx).active_controls())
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
                            .disabled(
                                !self.model.read(cx).active_controls()
                                    || (connect && connected >= 2),
                            )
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
        if let Some(&enabled) = self
            .model
            .read(cx)
            .state
            .general_settings
            .get(&GeneralSetting::Multipoint)
        {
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
                            .disabled(!self.model.read(cx).active_controls())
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
            if let Some(&enabled) = self.model.read(cx).state.general_settings.get(&setting) {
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
                SwitchSetting::PauseOnRemoval,
                "wear-pause",
                "Pause on removal",
                "Pause playback when you take off the headphones",
            ),
            (
                SwitchSetting::HeadGestures,
                "gestures",
                "Head gestures",
                "Nod to answer a call or shake your head to decline",
            ),
        ] {
            if let Some(checked) = setting.read(&self.model.read(cx).state) {
                has_settings = true;
                device_settings = device_settings.child(self.setting_row(
                    label,
                    detail,
                    checked,
                    id,
                    move |next| Change::Switch(setting, next),
                    cx,
                ));
            }
        }
        if let Some(&(value, fallback)) =
            self.model.read(cx).state.settings.get(&Setting::AutoPower)
        {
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
        if let Some(&(value, _)) = self
            .model
            .read(cx)
            .state
            .settings
            .get(&Setting::NoiseButton)
        {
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
        if let Some(&(value, _)) = self
            .model
            .read(cx)
            .state
            .settings
            .get(&Setting::GuidanceVolume)
        {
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
        if let Some(&(codec, _)) = self.model.read(cx).state.settings.get(&Setting::Codec) {
            has_settings = true;
            device_settings = device_settings.child(
                row(cx)
                    .child("Audio codec")
                    .child(muted(codec_label(codec), cx)),
            );
        }
        if self.model.read(cx).state.power_off {
            has_settings = true;
            device_settings = device_settings.child(row(cx).child("Headphone power").child(
                Button::new("power-off").outline().small().icon(IconName::Power).label("Power off")
                    .disabled(!self.model.read(cx).active_controls())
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
}
