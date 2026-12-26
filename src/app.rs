//! Single-source-of-truth application core driven by the WinUI dispatcher thread.
//! Thread-local bridge and wake-queue architecture adapted from Sonago (MIT License). See NOTICE.

mod bridge;

use std::{
    cell::RefCell,
    sync::{
        Arc,
        mpsc::{self, SyncSender},
    },
};

use serde::Serialize;
use windows_sys::Win32::Foundation::RECT;

use crate::{
    Result,
    bluetooth::Headset,
    preferences::{BatteryAlert, BatteryAlerts, Preferences},
    protocol::{NoiseChange, State},
    session::{self, Change, Command, Event},
    tray::{self, InstanceGuard, Tray, TrayEvent},
};

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static EVENTS: RefCell<Option<EventSender>> = const { RefCell::new(None) };
}

pub(crate) type Wake = extern "C" fn();

#[derive(Clone)]
struct EventSender {
    queue: mpsc::Sender<AppEvent>,
    wake: Wake,
}

impl EventSender {
    fn post(&self, event: AppEvent) {
        if self.queue.send(event).is_ok() {
            (self.wake)();
        }
    }
}

enum AppEvent {
    Tray(TrayEvent),
    Session(Event),
}

pub(crate) fn tray_event(event: TrayEvent) {
    EVENTS.with(|events| {
        if let Some(sender) = events.borrow().as_ref() {
            sender.post(AppEvent::Tray(event));
        }
    });
}

fn with_app<T>(action: impl FnOnce(&mut App) -> Result<T>) -> Result<T> {
    APP.with(|app| {
        let mut app = app.try_borrow_mut()?;
        action(app.as_mut().ok_or("Headphone Control is not running.")?)
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Connection {
    Searching,
    Offline,
    Connecting,
    Connected,
    Reconnecting,
    Closing,
}

#[derive(Serialize)]
pub(crate) struct NotificationPayload {
    pub(crate) title: String,
    pub(crate) body: String,
    pub(crate) sound: bool,
}

fn start(wake: Wake) -> Result<bool> {
    let Some(_instance) = tray::single_instance(tray::WINDOW_CLASS, tray::OPEN_MESSAGE)? else {
        return Ok(false);
    };
    let (preferences, load_error) = match Preferences::load() {
        Ok(value) => (value, None),
        Err(error) => (
            Preferences::default(),
            Some(format!("Couldn’t load local settings. {error}")),
        ),
    };
    let (queue, incoming) = mpsc::channel();
    let events = EventSender { queue, wake };
    let mut tray = Tray::new()?;
    let mut error = load_error;
    if let Err(err) = tray.set_shortcuts(&preferences.shortcuts) {
        error = Some(format!("Couldn’t register saved shortcuts. {err}"));
    }

    let worker_events = events.clone();
    let sender = match session::start(move |event| worker_events.post(AppEvent::Session(event))) {
        Ok(sender) => Some(sender),
        Err(err) => {
            error = Some(format!("Couldn’t start the Bluetooth worker. {err}"));
            None
        }
    };

    let mut app = App {
        tray,
        sender,
        incoming,
        connection: Connection::Offline,
        headsets: Vec::new(),
        state: Arc::default(),
        preferences,
        error,
        syncing: false,
        busy: false,
        auto_connect: true,
        current: None,
        alerts: BatteryAlerts::default(),
        next_noise: None,
        anchor: None,
        _instance,
    };

    if app.sender.is_some() {
        app.scan();
    }
    app.update_tray();

    APP.set(Some(app));
    EVENTS.set(Some(events));
    Ok(true)
}

fn stop() {
    EVENTS.take();
    if let Some(mut app) = APP.take() {
        if let Some(sender) = app.sender.take() {
            let _ = sender.try_send(Command::Close);
        }
        drop(app);
    }
}

struct App {
    // Drop the session sender and tray before the instance mutex guard.
    sender: Option<SyncSender<Command>>,
    tray: Tray,
    incoming: mpsc::Receiver<AppEvent>,
    connection: Connection,
    headsets: Vec<Headset>,
    state: Arc<State>,
    preferences: Preferences,
    error: Option<String>,
    syncing: bool,
    busy: bool,
    auto_connect: bool,
    current: Option<u64>,
    alerts: BatteryAlerts,
    next_noise: Option<NoiseChange>,
    anchor: Option<RECT>,
    _instance: InstanceGuard,
}

impl App {
    fn drain(
        &mut self,
        actions: &mut Vec<&'static str>,
        notifications: &mut Vec<NotificationPayload>,
    ) -> bool {
        let mut state_changed = false;
        while let Ok(event) = self.incoming.try_recv() {
            match event {
                AppEvent::Tray(tray_event) => {
                    if self.on_tray_event(tray_event, actions) {
                        state_changed = true;
                    }
                }
                AppEvent::Session(session_event) => {
                    self.on_session_event(session_event, notifications);
                    state_changed = true;
                }
            }
        }
        if state_changed {
            self.update_tray();
        }
        state_changed
    }

    fn on_tray_event(&mut self, event: TrayEvent, actions: &mut Vec<&'static str>) -> bool {
        match event {
            TrayEvent::OutsideClick => {
                actions.push("outside_click");
                false
            }
            TrayEvent::Toggle { activate, anchor } => {
                self.anchor = Some(anchor);
                actions.push(if activate {
                    "toggle_activate"
                } else {
                    "toggle"
                });
                false
            }
            TrayEvent::ContextMenu(rect) => {
                self.anchor = Some(rect);
                actions.push("context_menu");
                false
            }
            TrayEvent::OpenMain => {
                actions.push("open_main");
                false
            }
            TrayEvent::Noise(mode) => {
                self.change(Change::Noise(NoiseChange::Mode(mode)));
                true
            }
            TrayEvent::Resume => {
                self.resume();
                false
            }
            TrayEvent::Restore => {
                self.tray.restore();
                self.anchor = None;
                actions.push("layout_changed");
                false
            }
            TrayEvent::ThemeChanged => {
                self.tray.redraw_for_theme();
                false
            }
            TrayEvent::LayoutChanged => {
                self.anchor = None;
                actions.push("layout_changed");
                false
            }
            TrayEvent::Quit => {
                actions.push("quit");
                false
            }
        }
    }

    fn on_session_event(&mut self, event: Event, notifications: &mut Vec<NotificationPayload>) {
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
                        self.connect(headset);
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
                if let Some(alert) = alert {
                    let (title, body) = match alert {
                        BatteryAlert::Low(level) => (
                            "Headphone battery low".into(),
                            format!("WH-1000XM6 has {level}% battery remaining."),
                        ),
                        BatteryAlert::Full => (
                            "Headphones charged".into(),
                            "WH-1000XM6 is fully charged.".into(),
                        ),
                    };
                    notifications.push(NotificationPayload {
                        title,
                        body,
                        sound: self.preferences.notification_sound,
                    });
                }
            }
            Event::Synced => self.syncing = false,
            Event::Finished(error) => {
                self.busy = false;
                self.error = error;
                if let Some(change) = self.next_noise.take() {
                    self.change(Change::Noise(change));
                }
            }
            Event::Closed(error) => self.reset(Connection::Offline, error),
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
        self.tray.update(
            self.connection == Connection::Connected,
            self.state.battery,
            self.state.noise.map(|n| n.mode),
        );
    }

    fn send(&mut self, command: Command) -> bool {
        if self
            .sender
            .as_ref()
            .is_some_and(|sender| sender.try_send(command).is_ok())
        {
            self.error = None;
            true
        } else {
            self.error = Some("The Bluetooth worker is busy or unavailable.".into());
            false
        }
    }

    fn scan(&mut self) {
        if self.send(Command::Scan) && self.connection == Connection::Offline {
            self.connection = Connection::Searching;
        }
    }

    fn connect(&mut self, headset: Headset) {
        if !matches!(
            self.connection,
            Connection::Offline | Connection::Reconnecting
        ) {
            return;
        }
        if self.send(Command::Connect(headset)) {
            if self.current != Some(headset.address) {
                self.alerts = BatteryAlerts::default();
            }
            self.current = Some(headset.address);
            self.connection = Connection::Connecting;
            if self.preferences.preferred_headset != Some(headset.address) {
                let mut next = self.preferences.clone();
                next.preferred_headset = Some(headset.address);
                let _ = self.apply_preferences(next);
            }
        }
    }

    fn disconnect(&mut self) {
        if self.send(Command::Close) {
            self.connection = Connection::Closing;
        }
    }

    fn resume(&mut self) {
        if matches!(
            self.connection,
            Connection::Connected | Connection::Reconnecting
        ) {
            let _ = self.send(Command::Resume);
        }
    }

    fn change(&mut self, change: Change) {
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
        if self.send(Command::Change(change)) {
            self.busy = true;
        }
    }

    fn apply_preferences(&mut self, mut next: Preferences) -> Result<()> {
        next.low_battery = next.low_battery.map(|value| value.min(50));
        for shortcut in &mut next.shortcuts {
            *shortcut = shortcut.trim().to_owned();
        }
        let old = self.preferences.clone();
        if old.shortcuts != next.shortcuts {
            self.tray.set_shortcuts(&next.shortcuts)?;
        }
        let result = (|| -> Result<()> {
            if old.startup != next.startup {
                tray::set_startup(next.startup)?;
            }
            next.save()?;
            Ok(())
        })();
        if let Err(error) = result {
            if old.startup != next.startup {
                let _ = tray::set_startup(old.startup);
            }
            if old.shortcuts != next.shortcuts {
                let _ = self.tray.set_shortcuts(&old.shortcuts);
            }
            return Err(error);
        }
        self.preferences = next;
        self.error = None;
        Ok(())
    }
}
