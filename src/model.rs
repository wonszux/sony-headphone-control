use std::sync::{Arc, mpsc::SyncSender};

use gpui_kit::*;

use crate::{
    bluetooth::Headset,
    preferences::{BatteryAlerts, Preferences},
    protocol::{NoiseChange, State},
    session::{self, Change, Command, Event},
    windows::{self, Tray},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Connection {
    Searching,
    Offline,
    Connecting,
    Connected,
    Reconnecting,
    Closing,
}

impl Connection {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Searching => "Finding headphones…",
            Self::Offline => "Disconnected",
            Self::Connecting => "Connecting…",
            Self::Connected => "Connected",
            Self::Reconnecting => "Reconnecting…",
            Self::Closing => "Disconnecting…",
        }
    }
}

pub(crate) struct Model {
    pub(crate) connection: Connection,
    pub(crate) headsets: Vec<Headset>,
    pub(crate) state: Arc<State>,
    pub(crate) preferences: Preferences,
    pub(crate) tray: Option<Tray>,
    pub(crate) error: Option<String>,
    pub(crate) syncing: bool,
    pub(crate) busy: bool,
    sender: Option<SyncSender<Command>>,
    event_task: Option<Task<()>>,
    auto_connect: bool,
    current: Option<u64>,
    alerts: BatteryAlerts,
    next_noise: Option<NoiseChange>,
}

impl Model {
    pub(crate) fn new(tray: Option<Tray>, cx: &mut Context<Self>) -> Self {
        let (preferences, error) = match Preferences::load() {
            Ok(value) => (value, None),
            Err(error) => (
                Preferences::default(),
                Some(format!("Couldn’t load local settings. {error}")),
            ),
        };
        let mut model = Self {
            connection: Connection::Offline,
            headsets: Vec::new(),
            state: Arc::default(),
            preferences,
            tray,
            error,
            syncing: false,
            busy: false,
            sender: None,
            event_task: None,
            auto_connect: true,
            current: None,
            alerts: BatteryAlerts::default(),
            next_noise: None,
        };
        if let Some(tray) = &mut model.tray {
            tray.update(false, None);
            if let Err(error) = tray.set_shortcuts(model.preferences.shortcuts) {
                model.error = Some(format!(
                    "Windows couldn’t register the saved shortcuts. {error}"
                ));
            }
        }
        model.start(cx);
        model
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        match session::start() {
            Ok((sender, events)) => {
                self.sender = Some(sender);
                self.event_task = Some(cx.spawn(async move |this, cx| {
                    while let Ok(event) = events.recv().await {
                        if this
                            .update(cx, |model, cx| model.receive(event, cx))
                            .is_err()
                        {
                            return;
                        }
                    }
                    let _ = this.update(cx, |model, cx| {
                        model.sender = None;
                        model.receive(
                            Event::Closed(Some("The Bluetooth worker stopped.".into())),
                            cx,
                        );
                    });
                }));
                self.scan(cx);
            }
            Err(error) => self.report(format!("Couldn’t start the Bluetooth worker. {error}"), cx),
        }
    }

    fn receive(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Scanned(headsets) => {
                self.headsets = headsets;
                if self.connection == Connection::Searching {
                    self.connection = Connection::Offline;
                }
                if std::mem::take(&mut self.auto_connect) {
                    let next = self
                        .preferences
                        .preferred_headset
                        .and_then(|address| {
                            self.headsets
                                .iter()
                                .find(|headset| headset.address == address)
                                .copied()
                        })
                        .or_else(|| {
                            let [headset] = self.headsets.as_slice() else {
                                return None;
                            };
                            headset.connected.then_some(*headset)
                        });
                    if let Some(headset) = next {
                        self.connect(headset, cx);
                    }
                }
            }
            Event::Connecting { retry } => {
                if self.connection != Connection::Closing {
                    self.connection = if retry {
                        Connection::Reconnecting
                    } else {
                        Connection::Connecting
                    };
                }
            }
            Event::Ready => {
                if self.connection != Connection::Closing {
                    self.connection = Connection::Connected;
                }
                self.syncing = true;
                self.error = None;
            }
            Event::State(state) => {
                let alert = state
                    .battery
                    .filter(|battery| self.state.battery != Some(*battery))
                    .and_then(|battery| self.alerts.update(battery, &self.preferences));
                self.state = state;
                self.update_tray();
                if let (Some(alert), Some(tray)) = (alert, &self.tray) {
                    tray.notify(alert, self.preferences.notification_sound);
                }
            }
            Event::Synced => self.syncing = false,
            Event::Finished(error) => {
                self.busy = false;
                self.error = error;
                if let Some(change) = self.next_noise.take() {
                    self.change(Change::Noise(change), cx);
                }
            }
            Event::Closed(error) => {
                self.reset(Connection::Offline, error);
            }
            Event::Retrying(error) => {
                if self.connection != Connection::Closing {
                    self.reset(Connection::Reconnecting, Some(error));
                }
            }
            Event::Error(error) => {
                if self.connection == Connection::Searching {
                    self.connection = Connection::Offline;
                }
                self.error = Some(error);
            }
        }
        self.update_tray();
        cx.notify();
    }

    fn reset(&mut self, connection: Connection, error: Option<String>) {
        self.connection = connection;
        self.state = Arc::default();
        self.busy = false;
        self.syncing = false;
        self.next_noise = None;
        self.error = error;
    }

    fn update_tray(&mut self) {
        if let Some(tray) = &mut self.tray {
            tray.update(self.connection == Connection::Connected, self.state.battery);
        }
    }

    pub(crate) fn report(&mut self, error: impl Into<String>, cx: &mut Context<Self>) {
        self.error = Some(error.into());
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
            self.report("The Bluetooth worker is busy or unavailable.", cx);
            false
        }
    }

    pub(crate) fn scan(&mut self, cx: &mut Context<Self>) {
        if self.sender.is_none() {
            self.start(cx);
        } else if self.send(Command::Scan, cx) && self.connection == Connection::Offline {
            self.connection = Connection::Searching;
        }
    }

    pub(crate) fn connect(&mut self, headset: Headset, cx: &mut Context<Self>) {
        if !matches!(
            self.connection,
            Connection::Offline | Connection::Reconnecting
        ) {
            return;
        }
        if self.send(Command::Connect(headset), cx) {
            if self.current != Some(headset.address) {
                self.alerts = BatteryAlerts::default();
            }
            self.current = Some(headset.address);
            self.connection = Connection::Connecting;
            if self.preferences.preferred_headset != Some(headset.address) {
                self.edit_preferences(
                    |settings| settings.preferred_headset = Some(headset.address),
                    cx,
                );
            }
        }
    }

    pub(crate) fn disconnect(&mut self, cx: &mut Context<Self>) {
        if self.send(Command::Close, cx) {
            self.connection = Connection::Closing;
        }
    }

    pub(crate) fn resume(&mut self, cx: &mut Context<Self>) {
        if matches!(
            self.connection,
            Connection::Connected | Connection::Reconnecting
        ) {
            self.send(Command::Resume, cx);
        }
    }

    pub(crate) fn change(&mut self, change: Change, cx: &mut Context<Self>) {
        if self.connection != Connection::Connected {
            return;
        }
        if self.busy {
            if let Change::Noise(change) = change {
                self.next_noise = Some(change);
            }
            return;
        }
        if let Change::Noise(NoiseChange::Mode(mode)) = change
            && self.state.noise.is_some_and(|noise| noise.mode == mode)
        {
            return;
        }
        if self.send(Command::Change(change), cx) {
            self.busy = true;
        }
    }

    pub(crate) fn active_controls(&self) -> bool {
        self.connection == Connection::Connected && !self.busy
    }

    pub(crate) fn edit_preferences(
        &mut self,
        edit: impl FnOnce(&mut Preferences),
        cx: &mut Context<Self>,
    ) {
        let old = &self.preferences;
        let mut next = old.clone();
        edit(&mut next);
        if old.shortcuts != next.shortcuts {
            let result = self
                .tray
                .as_mut()
                .ok_or_else(|| std::io::Error::other("Windows integration is unavailable"))
                .and_then(|tray| tray.set_shortcuts(next.shortcuts));
            if let Err(error) = result {
                self.report(format!("Couldn’t register the shortcut. {error}"), cx);
                return;
            }
        }
        let result = (|| {
            if old.startup != next.startup {
                windows::set_startup(next.startup)?;
            }
            next.save()
        })();
        if let Err(error) = result {
            if old.startup != next.startup {
                let _ = windows::set_startup(old.startup);
            }
            if old.shortcuts != next.shortcuts
                && let Some(tray) = &mut self.tray
            {
                let _ = tray.set_shortcuts(old.shortcuts);
            }
            self.report(format!("Couldn’t save local settings. {error}"), cx);
            return;
        }
        self.preferences = next;
        self.error = None;
        cx.notify();
    }
}
