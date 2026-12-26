use super::*;
use gpui_kit::component::{
    IndexPath,
    searchable_list::SearchableListItem,
    select::{Select, SelectEvent, SelectState},
};
use std::{cell::Cell, cell::RefCell, rc::Rc};

#[derive(Clone, PartialEq, Eq)]
struct Choice(u8, SharedString);

impl SearchableListItem for Choice {
    type Value = u8;
    fn title(&self) -> SharedString {
        self.1.clone()
    }
    fn value(&self) -> &u8 {
        &self.0
    }
}

type SelectHandler = Rc<dyn Fn(u8, &mut App)>;

struct PickerState {
    state: Entity<SelectState<Vec<Choice>>>,
    choices: Vec<Choice>,
    selected: Rc<Cell<u8>>,
    pending_sync: Rc<Cell<bool>>,
    handler: Rc<RefCell<SelectHandler>>,
    _subscription: Subscription,
}

#[derive(IntoElement)]
pub(super) struct Picker {
    id: &'static str,
    title: &'static str,
    selected: u8,
    choices: Vec<Choice>,
    disabled: bool,
    handler: SelectHandler,
}

impl RenderOnce for Picker {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let index = self
            .choices
            .iter()
            .position(|choice| choice.0 == self.selected)
            .map(IndexPath::new);
        let count = self.choices.len();
        let callback = self.handler;
        let selected = self.selected;
        let choices = self.choices;
        let cache = window.use_keyed_state(SharedString::from(self.id), cx, |window, cx| {
            let state = cx.new(|cx| SelectState::new(choices.clone(), index, window, cx));
            let current_selected = Rc::new(Cell::new(selected));
            let pending_sync = Rc::new(Cell::new(false));
            let handler = Rc::new(RefCell::new(callback.clone()));
            let callback_ref = handler.clone();
            let selected_ref = current_selected.clone();
            let pending_ref = pending_sync.clone();
            let subscription = cx.subscribe_in(
                &state,
                window,
                move |_, _, event: &SelectEvent<Vec<Choice>>, window, cx| {
                    if let SelectEvent::Confirm(Some(value)) = event
                        && *value != selected_ref.get()
                    {
                        let value = *value;
                        let callback = callback_ref.borrow().clone();
                        pending_ref.set(true);
                        // Defer outside Select's ListState borrow so state updates and
                        // authoritative readbacks never re-enter ListState.
                        window.defer(cx, move |window, cx| {
                            callback(value, cx);
                            window.refresh();
                        });
                    }
                },
            );
            PickerState {
                state,
                choices: choices.clone(),
                selected: current_selected,
                pending_sync,
                handler,
                _subscription: subscription,
            }
        });
        let select_state = cache.update(cx, |picker, cx| {
            *picker.handler.borrow_mut() = callback;
            let choices_changed = picker.choices != choices;
            let selected_changed = picker.selected.get() != selected;
            let needs_sync = picker.pending_sync.replace(false);
            if choices_changed {
                picker.choices = choices;
                picker.selected.set(selected);
                picker.state.update(cx, |state, cx| {
                    state.set_items(picker.choices.clone(), window, cx);
                    state.set_selected_value(&selected, window, cx);
                });
            } else if selected_changed || needs_sync {
                picker.selected.set(selected);
                if picker.state.read(cx).selected_value() != Some(&selected) {
                    picker.state.update(cx, |state, cx| {
                        state.set_selected_value(&selected, window, cx);
                    });
                }
            }
            picker.state.clone()
        });
        div().w(rems(13.)).flex_none().child(
            Select::new(&select_state)
                .id(self.id)
                .small()
                .accessibility_label(self.title)
                .accessibility_id(self.id)
                .disabled(self.disabled || count < 2),
        )
    }
}

pub(super) fn picker<S: Into<SharedString>>(
    id: &'static str,
    title: &'static str,
    selected: u8,
    choices: impl IntoIterator<Item = (u8, S)>,
    disabled: bool,
    handler: impl Fn(u8, &mut App) + 'static,
) -> Picker {
    let mut choices: Vec<_> = choices
        .into_iter()
        .map(|(value, label)| Choice(value, label.into()))
        .collect();
    if !choices.iter().any(|choice| choice.0 == selected) {
        choices.insert(0, Choice(selected, "Other".into()));
    }
    Picker {
        id,
        title,
        selected,
        choices,
        disabled,
        handler: Rc::new(handler),
    }
}

impl HeadphoneView {
    pub(super) fn listening_switch(
        &self,
        label: &'static str,
        detail: &'static str,
        (value, secondary): (u8, u8),
        id: &'static str,
        setting: Setting,
        cx: &Context<Self>,
    ) -> Div {
        let checked = value == 0;
        let available = self
            .model
            .read(cx)
            .state
            .listening_available
            .get(&setting.query().kind)
            == Some(&true);
        let disabled = !(checked || available) || !self.model.read(cx).active_controls();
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

    pub(super) fn setting_row(
        &self,
        label: &'static str,
        detail: &'static str,
        checked: bool,
        id: &'static str,
        change: impl Fn(bool) -> Change + 'static,
        cx: &Context<Self>,
    ) -> Div {
        row(cx)
            .child(
                div()
                    .v_flex()
                    .gap_1()
                    .min_w_0()
                    .child(label)
                    .when(!detail.is_empty(), |row| row.child(muted(detail, cx))),
            )
            .child(
                Switch::new(id)
                    .checked(checked)
                    .accessibility_label(label)
                    .disabled(!self.model.read(cx).active_controls())
                    .on_click(cx.listener(move |view, checked: &bool, _, cx| {
                        view.change(change(*checked), cx)
                    })),
            )
    }

    pub(super) fn option_row(
        &self,
        label: &'static str,
        id: &'static str,
        selected: u8,
        choices: &[(u8, &'static str)],
        change: impl Fn(u8) -> Change + 'static,
        cx: &Context<Self>,
    ) -> Div {
        row(cx).child(label).child(self.choose_named(
            id,
            label,
            selected,
            choices.iter().copied(),
            change,
            cx,
        ))
    }

    pub(super) fn choose<S: Into<SharedString>>(
        &self,
        id: &'static str,
        selected: u8,
        choices: impl IntoIterator<Item = (u8, S)>,
        change: impl Fn(u8) -> Change + 'static,
        cx: &Context<Self>,
    ) -> Picker {
        self.choose_named(id, "EQ preset", selected, choices, change, cx)
    }

    fn choose_named<S: Into<SharedString>>(
        &self,
        id: &'static str,
        title: &'static str,
        selected: u8,
        choices: impl IntoIterator<Item = (u8, S)>,
        change: impl Fn(u8) -> Change + 'static,
        cx: &Context<Self>,
    ) -> Picker {
        let model = self.model.clone();
        picker(
            id,
            title,
            selected,
            choices,
            !model.read(cx).active_controls(),
            move |value, cx| {
                model.update(cx, |model, cx| model.change(change(value), cx));
            },
        )
    }

    pub(super) fn unavailable(&self, label: &'static str, cx: &Context<Self>) -> Div {
        div()
            .v_flex()
            .gap_2()
            .child(heading(label, cx))
            .child(muted(
                if self.model.read(cx).syncing {
                    "Reading from the headphones…"
                } else {
                    "The headphones didn’t report this control."
                },
                cx,
            ))
    }
}
