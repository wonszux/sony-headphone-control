use super::*;

impl HeadphoneView {
    pub(super) fn offline(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let working = !matches!(
            self.model.read(cx).connection,
            Connection::Offline | Connection::Reconnecting
        );
        let mut panel = div()
            .v_flex()
            .gap_4()
            .child(heading("Connect your headphones", cx))
            .child(muted(
                if self.model.read(cx).headsets.is_empty() {
                    "Pair your WH-1000XM6 in Windows Bluetooth settings, then refresh."
                } else {
                    "Turn on your headphones, then open a control connection."
                },
                cx,
            ));
        if !self.model.read(cx).headsets.is_empty() {
            let show_address = self.model.read(cx).headsets.len() > 1;
            panel = panel.child(
                div()
                    .v_flex()
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.border)
                    .children(self.model.read(cx).headsets.iter().enumerate().map(
                        |(ix, &headset)| {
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
                                            view.model
                                                .update(cx, |model, cx| model.connect(headset, cx))
                                        })),
                                )
                        },
                    )),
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
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.model.update(cx, |model, cx| model.scan(cx))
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
}
