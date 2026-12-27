//! Single-source-of-truth application core driven by the host dispatcher thread.
//! Thread-local bridge and wake-queue architecture adapted from Sonago (MIT License). See NOTICE.

mod bridge;

use std::{
    cell::RefCell,
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Instant,
};

use serde::Serialize;
use windows_sys::Win32::Foundation::RECT;

use crate::{
    Result,
    bluetooth::{Headset, RadioEvent},
    preferences::{BatteryAlert, BatteryAlerts, Preferences},
    protocol::{GeneralSetting, NoiseChange, Setting, State, SwitchSetting},
    session::{self, Change, Command, Event, Worker},
    tray::{self, InstanceGuard, Tray, TrayEvent},
};

const MAX_PENDING_CHANGES: usize = 8;

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static EVENTS: RefCell<Option<Arc<EventHub>>> = const { RefCell::new(None) };
}

pub(crate) type Wake = extern "C" fn();

struct EventHub {
    queue: mpsc::Sender<AppEvent>,
    wake: Mutex<Option<Wake>>,
    alive: AtomicBool,
}

impl EventHub {
    fn new(queue: mpsc::Sender<AppEvent>, wake: Option<Wake>) -> Arc<Self> {
        Arc::new(Self {
            queue,
            wake: Mutex::new(wake),
            alive: AtomicBool::new(true),
        })
    }

    fn post(&self, event: AppEvent) {
        if !self.alive.load(Ordering::Acquire) {
            return;
        }
        if self.queue.send(event).is_ok() {
            self.notify_host();
        }
    }

    fn set_wake(&self, wake: Option<Wake>) {
        if let Ok(mut guard) = self.wake.lock() {
            *guard = wake;
        }
        if self.alive.load(Ordering::Acquire) && wake.is_some() {
            self.notify_host();
        }
    }

    fn shutdown(&self) {
        self.alive.store(false, Ordering::Release);
        if let Ok(mut guard) = self.wake.lock() {
            *guard = None;
        }
    }

    fn notify_host(&self) {
        let wake = self.wake.lock().ok().and_then(|guard| *guard);
        if let Some(wake) = wake
            && self.alive.load(Ordering::Acquire)
        {
            wake();
        }
    }
}

enum AppEvent {
    Tray(TrayEvent),
    Session(Event),
}

pub(crate) fn tray_event(event: TrayEvent) {
    EVENTS.with(|events| {
        if let Some(hub) = events.borrow().as_ref() {
            hub.post(AppEvent::Tray(event));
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChangeKey {
    NoiseMode,
    NoiseLevel,
    NoiseVoice,
    NoiseAuto,
    NoiseSensitivity,
    Equalizer,
    Switch(SwitchSetting),
    Setting(Setting),
    General(GeneralSetting),
    RefreshDevices,
}

fn change_key(change: &Change) -> Option<ChangeKey> {
    match change {
        Change::Noise(NoiseChange::Mode(_)) => Some(ChangeKey::NoiseMode),
        Change::Noise(NoiseChange::Level(_)) => Some(ChangeKey::NoiseLevel),
        Change::Noise(NoiseChange::Voice(_)) => Some(ChangeKey::NoiseVoice),
        Change::Noise(NoiseChange::Automatic(_)) => Some(ChangeKey::NoiseAuto),
        Change::Noise(NoiseChange::Sensitivity(_)) => Some(ChangeKey::NoiseSensitivity),
        Change::Equalizer { .. } => Some(ChangeKey::Equalizer),
        Change::Switch(setting, _) => Some(ChangeKey::Switch(*setting)),
        Change::Setting(setting, _, _) => Some(ChangeKey::Setting(*setting)),
        Change::General(setting, _) => Some(ChangeKey::General(*setting)),
        Change::RefreshDevices => Some(ChangeKey::RefreshDevices),
        Change::Playback(_) | Change::Device { .. } | Change::PowerOff => None,
    }
}

#[derive(Default)]
struct ChangeQueue {
    items: VecDeque<Change>,
}

impl ChangeQueue {
    fn push(&mut self, change: Change) -> bool {
        if let Some(key) = change_key(&change)
            && let Some(slot) = self
                .items
                .iter_mut()
                .find(|existing| change_key(existing) == Some(key))
        {
            *slot = change;
            return true;
        }
        if self.items.len() >= MAX_PENDING_CHANGES {
            return false;
        }
        self.items.push_back(change);
        true
    }

    fn pop(&mut self) -> Option<Change> {
        self.items.pop_front()
    }

    fn clear(&mut self) {
        self.items.clear();
    }
}

fn start(wake: Option<Wake>) -> Result<bool> {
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
    let events = EventHub::new(queue, wake);
    let mut tray = Tray::new()?;
    let mut error = load_error;
    if let Err(err) = tray.set_shortcuts(&preferences.shortcuts) {
        error.get_or_insert_with(|| format!("Couldn’t register saved shortcuts. {err}"));
    }

    let worker_events = Arc::clone(&events);
    let worker = match session::start(move |event| worker_events.post(AppEvent::Session(event))) {
        Ok(worker) => Some(worker),
        Err(err) => {
            error.get_or_insert_with(|| format!("Couldn’t start the Bluetooth worker. {err}"));
            None
        }
    };

    let mut app = App {
        worker,
        tray,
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
        pending_changes: ChangeQueue::default(),
        anchor: None,
        _instance,
    };

    if app.worker.is_some() {
        app.scan();
    }
    app.update_tray();

    APP.set(Some(app));
    EVENTS.set(Some(events));
    Ok(true)
}

fn set_wake(wake: Option<Wake>) -> Result<()> {
    EVENTS.with(|events| {
        let events = events.borrow();
        let hub = events.as_ref().ok_or("Headphone Control is not running.")?;
        hub.set_wake(wake);
        Ok(())
    })
}

fn stop() {
    // Disarm wake notifications BEFORE joining the Bluetooth worker so the host
    // delegate can never be invoked after shutdown starts.
    if let Some(hub) = EVENTS.take() {
        hub.shutdown();
    }
    if let Some(mut app) = APP.take() {
        if let Some(mut worker) = app.worker.take() {
            worker.stop();
        }
        drop(app);
    }
}

struct App {
    // Drop the session worker (joining its thread) and tray before the instance mutex guard.
    worker: Option<Worker>,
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
    pending_changes: ChangeQueue,
    anchor: Option<RECT>,
    _instance: InstanceGuard,
}

impl App {
    fn drain(&mut self, actions: &mut Vec<&'static str>) -> bool {
        let mut state_changed = false;
        while let Ok(event) = self.incoming.try_recv() {
            match event {
                AppEvent::Tray(tray_event) => {
                    if self.on_tray_event(tray_event, actions) {
                        state_changed = true;
                    }
                }
                AppEvent::Session(session_event) => {
                    self.on_session_event(session_event);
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
                if actions.last() == Some(&"toggle") {
                    actions.pop();
                }
                actions.push("open_main");
                false
            }
            TrayEvent::Noise(mode) => {
                self.change(Change::Noise(NoiseChange::Mode(mode)));
                true
            }
            TrayEvent::Resume => {
                self.tray.refresh_radios();
                self.notify_worker(Command::Resume(Instant::now()));
                false
            }
            TrayEvent::Bluetooth(RadioEvent::Link(change)) => {
                if self.current == Some(change.address) {
                    self.notify_worker(Command::LinkChanged(change));
                }
                self.headsets
                    .iter_mut()
                    .find(|headset| headset.address == change.address)
                    .is_some_and(|headset| {
                        std::mem::replace(&mut headset.connected, change.connected)
                            != change.connected
                    })
            }
            TrayEvent::Bluetooth(RadioEvent::Available) => {
                self.tray.refresh_radios();
                self.notify_worker(Command::RadioAvailable(Instant::now()));
                false
            }
            TrayEvent::Restore => {
                self.tray.restore();
                self.anchor = None;
                actions.push("layout_changed");
                false
            }
            TrayEvent::ThemeChanged => {
                self.tray.refresh_appearance();
                false
            }
            TrayEvent::LayoutChanged => {
                self.anchor = None;
                self.tray.refresh_appearance();
                actions.push("layout_changed");
                false
            }
            TrayEvent::Quit => {
                actions.push("quit");
                false
            }
        }
    }

    fn on_session_event(&mut self, event: Event) {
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
                            "Headphone battery low",
                            format!("WH-1000XM6 has {level}% battery remaining."),
                        ),
                        BatteryAlert::Full => (
                            "Headphones charged",
                            "WH-1000XM6 is fully charged.".to_owned(),
                        ),
                    };
                    self.tray
                        .notify_balloon(title, &body, self.preferences.notification_sound);
                }
            }
            Event::Synced => self.syncing = false,
            Event::Finished(error) => {
                self.busy = false;
                self.error = error;
                self.flush_pending_changes();
            }
            Event::Closed(error) => self.reset(Connection::Offline, error),
            Event::Retrying(error) => {
                if self.connection != Connection::Closing {
                    self.reset(Connection::Reconnecting, error);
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
        self.pending_changes.clear();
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
            .worker
            .as_ref()
            .is_some_and(|worker| worker.try_send(command).is_ok())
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

    fn resolve_connect_target(&self, address: Option<u64>) -> Option<Headset> {
        if let Some(address) = address {
            return Some(
                self.headsets
                    .iter()
                    .find(|headset| headset.address == address)
                    .copied()
                    .unwrap_or(Headset {
                        address,
                        connected: false,
                    }),
            );
        }
        self.preferences
            .preferred_headset
            .and_then(|preferred| {
                self.headsets
                    .iter()
                    .find(|headset| headset.address == preferred)
                    .copied()
            })
            .or_else(|| self.headsets.first().copied())
    }

    fn connect(&mut self, headset: Headset) {
        if !matches!(
            self.connection,
            Connection::Offline | Connection::Reconnecting | Connection::Searching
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
                if let Err(err) = self.apply_preferences(next) {
                    self.error = Some(format!("Connected, but couldn’t save preferences. {err}"));
                }
            }
        }
    }

    fn disconnect(&mut self) {
        if self.send(Command::Close) {
            self.auto_connect = false;
            self.pending_changes.clear();
            self.connection = Connection::Closing;
        }
    }

    fn notify_worker(&self, command: Command) {
        if let Some(worker) = &self.worker {
            let _ = worker.try_send(command);
        }
    }

    fn change(&mut self, change: Change) {
        if self.connection != Connection::Connected {
            return;
        }
        if self.busy {
            if !self.pending_changes.push(change) {
                self.error = Some("Too many pending commands. Wait a moment and try again.".into());
            }
            return;
        }
        self.dispatch_change(change);
    }

    fn flush_pending_changes(&mut self) {
        while !self.busy
            && self.connection == Connection::Connected
            && let Some(next) = self.pending_changes.pop()
        {
            self.dispatch_change(next);
        }
    }

    fn dispatch_change(&mut self, change: Change) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::NoiseMode;

    #[test]
    fn change_queue_coalesces_matching_keys_and_preserves_distinct_commands() {
        let mut queue = ChangeQueue::default();
        assert!(queue.push(Change::Noise(NoiseChange::Mode(NoiseMode::Ambient))));
        assert!(queue.push(Change::Noise(NoiseChange::Level(10))));
        assert!(queue.push(Change::Switch(SwitchSetting::Dsee, true)));
        assert!(queue.push(Change::Noise(NoiseChange::Level(18))));
        assert!(queue.push(Change::Switch(SwitchSetting::Dsee, false)));

        assert!(matches!(
            queue.pop(),
            Some(Change::Noise(NoiseChange::Mode(NoiseMode::Ambient)))
        ));
        assert!(matches!(
            queue.pop(),
            Some(Change::Noise(NoiseChange::Level(18)))
        ));
        assert!(matches!(
            queue.pop(),
            Some(Change::Switch(SwitchSetting::Dsee, false))
        ));
        assert!(queue.pop().is_none());
    }

    #[test]
    fn change_queue_enforces_capacity_instead_of_unbounded_growth() {
        let mut queue = ChangeQueue::default();
        for _ in 0..MAX_PENDING_CHANGES {
            assert!(queue.push(Change::Playback(crate::protocol::PlaybackAction::Next)));
        }
        assert!(!queue.push(Change::Playback(crate::protocol::PlaybackAction::Next)));
        queue.clear();
        assert!(queue.pop().is_none());
    }
}
