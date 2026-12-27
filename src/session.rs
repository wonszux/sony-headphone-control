use std::{
    collections::VecDeque,
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError, TrySendError},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use serde::Deserialize;

use crate::{
    bluetooth::{self, Headset, LinkChange, Rfcomm},
    frame::{self, ACK, Decoder, Frame, TABLE_1, TABLE_2},
    protocol::{
        self, EQ, EQ_CAPABILITY, Equalizer, FIRMWARE, FUNCTIONS, FUNCTIONS_T2, GeneralSetting,
        MODEL, NoiseChange, PROTOCOL_INFO, PlaybackAction, Query, Setting, State, SwitchSetting,
    },
};

const REPLY_TIMEOUT: Duration = Duration::from_millis(1800);
const READ_INTERVAL: Duration = Duration::from_millis(120);
const BATTERY_INTERVAL: Duration = Duration::from_secs(60);
const MODEL_NAME: &str = "WH-1000XM6";

pub(crate) enum Command {
    Scan,
    Connect(Headset),
    Close,
    Resume(Instant),
    RadioAvailable(Instant),
    LinkChanged(LinkChange),
    #[cfg(test)]
    DropLink,
    Change(Change),
}

#[derive(Clone)]
pub(crate) enum Change {
    Noise(NoiseChange),
    Equalizer {
        preset: u8,
        bands: Option<[i8; 10]>,
    },
    Setting(Setting, u8, u8),
    Switch(SwitchSetting, bool),
    General(GeneralSetting, bool),
    Playback(PlaybackAction),
    Device {
        address: String,
        action: DeviceAction,
    },
    RefreshDevices,
    PowerOff,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DeviceAction {
    Connect,
    Disconnect,
    SwitchAudio,
}

pub(crate) enum Event {
    Scanned(Vec<Headset>),
    Connecting { retry: bool },
    Ready,
    State(Arc<State>),
    Synced,
    Finished(Option<String>),
    Closed(Option<String>),
    Retrying(Option<String>),
    Error(String),
}

pub(crate) struct Worker {
    sender: Option<SyncSender<Command>>,
    cancelled: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Worker {
    pub(crate) fn try_send(&self, command: Command) -> Result<(), TrySendError<Command>> {
        match &self.sender {
            Some(sender) => sender.try_send(command),
            None => Err(TrySendError::Disconnected(command)),
        }
    }

    pub(crate) fn stop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        if let Some(sender) = self.sender.take() {
            let _ = sender.try_send(Command::Close);
            drop(sender);
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop();
    }
}

pub(crate) fn start(emit: impl Fn(Event) + Send + 'static) -> io::Result<Worker> {
    let (commands, inbox) = mpsc::sync_channel(16);
    let cancelled = Arc::new(AtomicBool::new(false));
    let worker_cancelled = Arc::clone(&cancelled);
    let handle = std::thread::Builder::new()
        .name("sony-rfcomm".into())
        .spawn(move || supervise(inbox, worker_cancelled, emit))?;
    Ok(Worker {
        sender: Some(commands),
        cancelled,
        handle: Some(handle),
    })
}

fn scan(emit: &impl Fn(Event)) {
    let event = match bluetooth::paired_headsets() {
        Ok(headsets) => Event::Scanned(headsets),
        Err(error) => Event::Error(format!("Can’t read Windows Bluetooth devices. {error}")),
    };
    emit(event);
}

fn retry_delay(failures: usize) -> Duration {
    const DELAYS: [u64; 5] = [2, 5, 10, 30, 60];
    Duration::from_secs(DELAYS[failures.min(DELAYS.len() - 1)])
}

#[derive(Clone, Copy)]
struct Retry {
    headset: Headset,
    deadline: Instant,
    accept_events_since: Instant,
}

impl Retry {
    fn wake(&mut self, command: Command) {
        let observed = match command {
            Command::LinkChanged(change)
                if change.connected && change.address == self.headset.address =>
            {
                change.observed
            }
            Command::Resume(observed) | Command::RadioAvailable(observed) => observed,
            _ => return,
        };
        if observed >= self.accept_events_since {
            self.deadline = self.deadline.min(observed);
        }
    }
}

fn supervise(commands: Receiver<Command>, cancelled: Arc<AtomicBool>, emit: impl Fn(Event)) {
    let mut pending: Option<Retry> = None;
    let mut failures = 0usize;
    loop {
        if cancelled.load(Ordering::Acquire) {
            return;
        }
        let command = match pending {
            Some(retry) => {
                match commands
                    .recv_timeout(retry.deadline.saturating_duration_since(Instant::now()))
                {
                    Err(RecvTimeoutError::Timeout) => Command::Connect(retry.headset),
                    Ok(command) => command,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
            None => match commands.recv() {
                Ok(command) => command,
                Err(_) => return,
            },
        };
        if cancelled.load(Ordering::Acquire) {
            return;
        }
        match command {
            Command::Scan => scan(&emit),
            Command::Resume(_) | Command::RadioAvailable(_) | Command::LinkChanged(_) => {
                if let Some(retry) = &mut pending {
                    retry.wake(command);
                }
            }
            #[cfg(test)]
            Command::DropLink => {}
            Command::Close => {
                pending = None;
                emit(Event::Closed(None));
            }
            Command::Change(_) => {
                emit(Event::Finished(Some(
                    "Connect the headphones first.".into(),
                )));
            }
            Command::Connect(headset) => {
                let retry = pending
                    .take()
                    .is_some_and(|previous| previous.headset.address == headset.address);
                if !retry {
                    failures = 0;
                }
                emit(Event::Connecting { retry });
                let mut established_at = None;
                let result = Session::open(headset, Arc::clone(&cancelled)).and_then(|mut link| {
                    failures = 0;
                    let ready_at = Instant::now();
                    established_at = Some(ready_at);
                    link.run(headset, ready_at, &commands, &emit)
                });
                match result {
                    Ok(()) => {
                        emit(Event::Closed(None));
                    }
                    Err(Error::Cancelled) => return,
                    Err(error @ Error::Rejected(_)) => {
                        emit(Event::Closed(Some(error.message())));
                    }
                    Err(error) => {
                        if cancelled.load(Ordering::Acquire) {
                            return;
                        }
                        let now = Instant::now();
                        pending = Some(Retry {
                            headset,
                            deadline: now + retry_delay(failures),
                            // An attempt can itself establish an ACL. Only a later event
                            // can supersede its backoff. Preserve events queued as a live
                            // session was ending so a quick power cycle is not missed.
                            accept_events_since: established_at.unwrap_or(now),
                        });
                        failures = failures.saturating_add(1);
                        let expected = error.is_link_loss()
                            || matches!(error, Error::NoReply)
                                && (retry || established_at.is_some());
                        emit(Event::Retrying((!expected).then(|| error.message())));
                    }
                }
            }
        }
    }
}

struct Session {
    io: Rfcomm,
    cancelled: Arc<AtomicBool>,
    decoder: Decoder,
    queued: VecDeque<Frame>,
    sequence: u8,
    state: State,
    capabilities: Vec<u8>,
    table_2: bool,
    battery_query: Option<Query>,
}

#[derive(Debug)]
enum Error {
    Io(io::Error),
    LinkLost,
    NoReply,
    Rejected(&'static str),
    Cancelled,
}

impl Error {
    fn is_link_loss(&self) -> bool {
        matches!(self, Self::LinkLost)
            || matches!(self, Self::Io(error) if bluetooth::link_unavailable(error))
    }

    fn message(self) -> String {
        match self {
            Self::Io(error) => match error.raw_os_error() {
                Some(10048 | 10056) => "The Sony control channel is busy. Close Sony Sound Connect or another controller, then retry.".into(),
                _ => format!("Windows Bluetooth connection failed. {error}"),
            },
            Self::LinkLost => "The Sony control connection closed.".into(),
            Self::NoReply => "The headphones didn’t answer. Try again if another device is using the Sony control channel.".into(),
            Self::Rejected(message) => message.into(),
            Self::Cancelled => "Connection cancelled.".into(),
        }
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        if error.kind() == io::ErrorKind::Interrupted {
            Self::Cancelled
        } else {
            Self::Io(error)
        }
    }
}

impl Session {
    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    fn open(headset: Headset, cancelled: Arc<AtomicBool>) -> Result<Self, Error> {
        if cancelled.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        let mut link = Self {
            io: Rfcomm::open(headset, &cancelled)?,
            cancelled,
            decoder: Decoder::default(),
            queued: VecDeque::new(),
            sequence: 0,
            state: State::default(),
            capabilities: Vec::new(),
            table_2: false,
            battery_query: None,
        };
        let info = link.query(PROTOCOL_INFO)?;
        if info.get(6) != Some(&0) {
            return Err(Error::Rejected(
                "The headset doesn’t report Sony MDR V2 support.",
            ));
        }
        link.table_2 = info.get(7) == Some(&0);
        if protocol::device_string(&link.query(MODEL)?).as_deref() != Some(MODEL_NAME) {
            return Err(Error::Rejected(
                "This control service belongs to a different headphone model.",
            ));
        }
        if let Some(firmware) = link
            .optional(FIRMWARE)?
            .and_then(|bytes| protocol::device_string(&bytes))
        {
            link.state.firmware = firmware;
        }
        link.capabilities = protocol::functions(&link.query(FUNCTIONS)?).ok_or(Error::Rejected(
            "The headset returned an incomplete feature list.",
        ))?;
        // Confirm every control with a read before exposing it, including features sent unsolicited.
        link.state.settings.clear();
        link.state.controller_address = link.io.local_address();
        link.state.power_off = link.supports(0x23);
        link.battery_query = if link.supports(0x20) {
            Some(Query::new(0x22, 0))
        } else if link.supports(0x28) {
            Some(Query::new(0x22, 8))
        } else {
            None
        };
        Ok(link)
    }

    fn supports(&self, function: u8) -> bool {
        self.capabilities.contains(&function)
    }

    fn next(&mut self, wait: Duration) -> Result<Option<Frame>, Error> {
        if self.queued.is_empty() {
            let mut buffer = [0; 4096];
            let count = self.io.read(&mut buffer, wait)?;
            self.queued.extend(self.decoder.feed(&buffer[..count]));
        }
        let Some(frame) = self.queued.pop_front() else {
            return Ok(None);
        };
        // The peer ACK drives our transmit sequence. Notifications have their
        // own receive sequence, which we invert only when acknowledging them.
        if frame.kind == ACK {
            self.sequence = frame.sequence;
        }
        if matches!(frame.kind, TABLE_1 | TABLE_2) {
            self.io
                .write(&frame::encode(ACK, 1 - frame.sequence, &[]))?;
            self.state.apply(&frame);
        }
        Ok(Some(frame))
    }

    fn drain(&mut self) -> Result<(), Error> {
        for _ in 0..64 {
            if self.next(Duration::ZERO)?.is_none() {
                break;
            }
        }
        Ok(())
    }

    fn await_frame(
        &mut self,
        wait: Duration,
        matches: impl Fn(&Frame) -> bool,
    ) -> Result<Frame, Error> {
        let deadline = Instant::now() + wait;
        loop {
            if self.is_cancelled() {
                return Err(Error::Cancelled);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(Error::NoReply);
            }
            let slice = remaining.min(READ_INTERVAL);
            if let Some(frame) = self.next(slice)?
                && matches(&frame)
            {
                return Ok(frame);
            }
        }
    }

    fn query(&mut self, query: Query) -> Result<Vec<u8>, Error> {
        self.drain()?;
        self.io
            .write(&frame::encode(query.table, self.sequence, &query.request()))?;
        // The matched return also proves receipt even if the command's ACK came separately.
        Ok(self
            .await_frame(REPLY_TIMEOUT, |frame| query.matches(frame))?
            .payload)
    }

    fn optional(&mut self, query: Query) -> Result<Option<Vec<u8>>, Error> {
        match self.query(query) {
            Ok(payload) => Ok(Some(payload)),
            Err(Error::NoReply) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn write(&mut self, table: u8, payload: &[u8]) -> Result<(), Error> {
        self.drain()?;
        let expected = 1 - self.sequence;
        self.io
            .write(&frame::encode(table, self.sequence, payload))?;
        self.await_frame(REPLY_TIMEOUT, |frame| {
            frame.kind == ACK && frame.sequence == expected
        })?;
        Ok(())
    }

    fn run(
        &mut self,
        headset: Headset,
        ready_at: Instant,
        commands: &Receiver<Command>,
        emit: &impl Fn(Event),
    ) -> Result<(), Error> {
        emit(Event::Ready);
        let mut snapshot: Option<Arc<State>> = None;
        let mut send_state = |state: &State| {
            if snapshot.as_deref() != Some(state) {
                let state = Arc::new(state.clone());
                emit(Event::State(state.clone()));
                snapshot = Some(state);
            }
        };
        send_state(&self.state);
        let mut reads = self.initial_reads();
        let mut synced = false;
        let mut check_link = Instant::now() + BATTERY_INTERVAL;
        let mut missed_polls = 0;
        loop {
            if self.is_cancelled() {
                return Err(Error::Cancelled);
            }
            match commands.try_recv() {
                Ok(Command::Close) | Err(TryRecvError::Disconnected) => return Ok(()),
                Ok(Command::Connect(requested)) if requested.address == headset.address => {}
                Ok(Command::Connect(_)) => {
                    emit(Event::Error(
                        "Disconnect the current headset before connecting another.".into(),
                    ));
                }
                Ok(Command::Scan) => scan(emit),
                Ok(Command::Resume(_)) => {
                    check_link = Instant::now();
                    missed_polls = 0;
                    reads = self.initial_reads();
                }
                Ok(Command::LinkChanged(change))
                    if change.address == headset.address
                        && !change.connected
                        && change.observed >= ready_at =>
                {
                    return Err(Error::LinkLost);
                }
                Ok(Command::LinkChanged(_) | Command::RadioAvailable(_)) => {}
                #[cfg(test)]
                Ok(Command::DropLink) => return Err(Error::NoReply),
                Ok(Command::Change(Change::PowerOff)) if self.state.power_off => {
                    match self.write(TABLE_1, &[0x24, 3, 1]) {
                        Ok(()) => return Err(Error::LinkLost),
                        Err(error) if error.is_link_loss() => return Err(error),
                        Err(error) => {
                            emit(Event::Finished(Some(error.message())));
                        }
                    }
                }
                Ok(Command::Change(change)) => {
                    let error = match self.change(change) {
                        Err(Error::Cancelled) => return Err(Error::Cancelled),
                        Err(Error::Io(error)) => return Err(Error::Io(error)),
                        Err(error) => Some(error.message()),
                        Ok(()) => None,
                    };
                    send_state(&self.state);
                    emit(Event::Finished(error));
                }
                Err(TryRecvError::Empty) => {
                    if let Some(query) = reads.pop_front() {
                        self.read_initial(query, &mut reads)?;
                    } else if !synced {
                        synced = true;
                        emit(Event::Synced);
                    } else if Instant::now() >= check_link {
                        let query = self.battery_query.unwrap_or(PROTOCOL_INFO);
                        if self.optional(query)?.is_some() {
                            missed_polls = 0;
                        } else {
                            missed_polls += 1;
                            if missed_polls == 2 {
                                return Err(Error::NoReply);
                            }
                        }
                        check_link = Instant::now()
                            + if missed_polls == 0 {
                                BATTERY_INTERVAL
                            } else {
                                Duration::from_secs(3)
                            };
                    } else {
                        self.next(READ_INTERVAL)?;
                    }
                }
            }
            send_state(&self.state);
        }
    }

    fn read_initial(&mut self, query: Query, reads: &mut VecDeque<Query>) -> Result<(), Error> {
        let payload = self.optional(query)?;
        if query == FUNCTIONS_T2 {
            let support = payload
                .as_deref()
                .and_then(protocol::functions)
                .unwrap_or_default();
            self.state.source_switch = support.contains(&0x31);
            if support.contains(&0x32) || support.contains(&0x33) || support.is_empty() {
                reads.push_front(Query::peripheral(2));
            } else if support.contains(&0x30) {
                reads.push_front(Query::peripheral(0));
            }
            if support.contains(&0x42) || support.contains(&0x43) {
                reads.push_back(Setting::GuidanceVolume.query());
            }
        } else if query.command == 0xd0 && self.state.general_slots.contains_key(&query.kind) {
            reads.push_front(Query::new(0xd6, query.kind));
        }
        Ok(())
    }

    fn initial_reads(&self) -> VecDeque<Query> {
        let mut reads = VecDeque::new();
        reads.extend(self.battery_query);
        if self.supports(0x6b) {
            reads.push_back(Query::new(0x66, 0x17));
        } else if self.supports(0x6d) {
            reads.push_back(Query::new(0x66, 0x19));
        }
        if self.supports(0x50) || self.supports(0x57) {
            reads.push_back(EQ);
            reads.push_back(if self.supports(0x57) {
                EQ_CAPABILITY
            } else {
                Query::new(0x50, 0)
            });
        }
        if self.table_2 {
            reads.push_back(FUNCTIONS_T2);
        }
        for setting in Setting::ALL {
            let query = setting.query();
            if query.table != TABLE_1 || !self.supports(setting.capability()) {
                continue;
            }
            if matches!(setting, Setting::Cinema | Setting::BackgroundMusic) {
                reads.push_back(Query::new(0xe2, query.kind));
            }
            reads.push_back(query);
        }
        reads.extend(
            (0xd1..=0xd4)
                .filter(|kind| self.supports(*kind))
                .map(|kind| Query::new(0xd0, kind)),
        );
        reads
    }

    fn verify(&mut self, query: Query, confirmed: impl Fn(&State) -> bool) -> Result<(), Error> {
        // Prefer the headset's change notification. XM6 can announce the selected
        // noise mode while a later GET reports the current DSP effect as inactive.
        let notify_deadline = Instant::now() + Duration::from_millis(650);
        while !confirmed(&self.state) {
            if self.is_cancelled() {
                return Err(Error::Cancelled);
            }
            let remaining = notify_deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            self.next(remaining.min(READ_INTERVAL))?;
        }
        if confirmed(&self.state) {
            return Ok(());
        }
        for _ in 0..3 {
            if self.is_cancelled() {
                return Err(Error::Cancelled);
            }
            // Some DSP settings report the previous value while transitioning.
            let _ = self.optional(query)?;
            if confirmed(&self.state) {
                return Ok(());
            }
            self.next(Duration::from_millis(180).min(READ_INTERVAL))?;
            if confirmed(&self.state) {
                return Ok(());
            }
        }
        Err(Error::Rejected(
            "The headphones didn’t confirm the requested change.",
        ))
    }

    fn change(&mut self, change: Change) -> Result<(), Error> {
        let change = match change {
            Change::Switch(setting, enabled) => {
                Change::Setting(setting.setting(), setting.value(enabled), 0)
            }
            change => change,
        };
        match change {
            Change::Noise(change) => {
                self.drain()?;
                let wanted = self
                    .state
                    .noise
                    .and_then(|noise| change.apply(noise))
                    .ok_or(Error::Rejected(
                        "This noise control is currently unavailable.",
                    ))?;
                self.write(TABLE_1, &wanted.encode())?;
                self.verify(wanted.query(), |state| {
                    state.noise.is_some_and(|noise| change.confirms(noise))
                })
            }
            Change::Equalizer { preset, bands }
                if self.state.eq.is_some()
                    && (preset != protocol::CUSTOM_EQ || bands.is_some()) =>
            {
                self.write(TABLE_1, &Equalizer::encode(preset, bands))?;
                self.verify(EQ, |state| {
                    state.eq.as_ref().is_some_and(|eq| {
                        eq.preset == preset && bands.is_none_or(|bands| eq.bands == Some(bands))
                    })
                })
            }
            Change::Setting(setting, value, secondary)
                if self.state.settings.contains_key(&setting) =>
            {
                let payload = setting
                    .encode(value, secondary)
                    .ok_or(Error::Rejected("This setting value is unavailable."))?;
                let query = setting.query();
                if matches!(setting, Setting::BackgroundMusic | Setting::Cinema)
                    && value == 0
                    && (self.optional(Query::new(0xe2, query.kind))?.is_none()
                        || self.state.listening_available.get(&query.kind) != Some(&true))
                {
                    return Err(Error::Rejected(
                        "The headphones report that this listening mode is currently unavailable.",
                    ));
                }
                self.write(query.table, &payload)?;
                self.verify(query, |state| {
                    state
                        .settings
                        .get(&setting)
                        .is_some_and(|&(current, extra)| {
                            value == current
                                && (!matches!(
                                    setting,
                                    Setting::SpeakDetails | Setting::BackgroundMusic
                                ) || extra == secondary)
                        })
                })
            }
            Change::General(setting, enabled)
                if self.state.general_settings.contains_key(&setting) =>
            {
                let (&kind, _) = self
                    .state
                    .general_slots
                    .iter()
                    .find(|&(_, &key)| key == setting)
                    .ok_or(Error::Rejected("The headset didn’t identify this setting."))?;
                self.write(TABLE_1, &[0xd8, kind, 0, u8::from(!enabled)])?;
                self.verify(Query::new(0xd6, kind), |state| {
                    state.general_settings.get(&setting) == Some(&enabled)
                })
            }
            Change::Playback(control)
                if self
                    .state
                    .settings
                    .get(&Setting::Playback)
                    .is_some_and(|&(status, _)| status == 0) =>
            {
                self.write(TABLE_1, &[0xa4, 1, 0, control.wire()])?;
                self.optional(Setting::Playback.query())?;
                Ok(())
            }
            Change::Device { address, action } => self.device_action(&address, action),
            Change::RefreshDevices if self.table_2 => {
                let kind = self.state.multipoint.as_ref().map_or(2, |list| list.kind);
                self.query(Query::peripheral(kind))?;
                Ok(())
            }
            _ => Err(Error::Rejected("This feature is currently unavailable.")),
        }
    }

    fn device_action(&mut self, address: &str, action: DeviceAction) -> Result<(), Error> {
        let list = self
            .state
            .multipoint
            .as_ref()
            .ok_or(Error::Rejected("No paired-device list is available."))?;
        if action == DeviceAction::Disconnect
            && self
                .state
                .controller_address
                .is_some_and(|local| bluetooth::address_text(local) == address)
        {
            return Err(Error::Rejected(
                "Disconnect this PC’s audio in Windows Bluetooth settings.",
            ));
        }
        let kind = list.kind;
        let device = list
            .devices
            .iter()
            .find(|device| device.address == address)
            .ok_or(Error::Rejected(
                "The device is no longer paired with the headphones.",
            ))?;
        let mut payload = vec![0x3c];
        match action {
            DeviceAction::Connect
                if device.slot == 0
                    && list
                        .devices
                        .iter()
                        .filter(|device| device.slot != 0)
                        .count()
                        < 2 =>
            {
                payload.extend([kind, 1])
            }
            DeviceAction::Disconnect if device.slot != 0 => payload.extend([kind, 0]),
            DeviceAction::SwitchAudio if device.slot != 0 && self.state.source_switch => {
                payload.push(1)
            }
            _ => return Err(Error::Rejected("This Multipoint action is unavailable.")),
        }
        payload.extend(address.bytes());
        self.drain()?;
        self.io
            .write(&frame::encode(TABLE_2, self.sequence, &payload))?;
        let is_switch = action == DeviceAction::SwitchAudio;
        let matches_outcome = |frame: &Frame| {
            let [0x3d, inquiry, details @ ..] = frame.payload.as_slice() else {
                return false;
            };
            if frame.kind != TABLE_2 {
                return false;
            }
            match (is_switch, details) {
                (true, [_, mac @ ..]) => {
                    *inquiry == 1 && mac.eq_ignore_ascii_case(address.as_bytes())
                }
                (false, [op, _, mac @ ..]) => {
                    *inquiry == kind
                        && *op == payload[2]
                        && mac.eq_ignore_ascii_case(address.as_bytes())
                }
                _ => false,
            }
        };
        let result = self.await_frame(Duration::from_secs(3), matches_outcome);
        if let Ok(frame) = &result {
            if is_switch {
                match frame.payload[2] {
                    0 => {}
                    2 => return Err(Error::Rejected("The headphones are on a call.")),
                    3 => {
                        return Err(Error::Rejected(
                            "The selected device has no active media connection.",
                        ));
                    }
                    4 => {
                        return Err(Error::Rejected(
                            "The headset’s voice assistant currently has priority.",
                        ));
                    }
                    _ => {
                        return Err(Error::Rejected(
                            "The headphones couldn’t switch audio sources.",
                        ));
                    }
                }
            } else {
                match frame.payload[3] & 0x0f {
                    0 | 2 => {}
                    3 => {
                        return Err(Error::Rejected(
                            "The headphones are busy. Try again in a moment.",
                        ));
                    }
                    _ => {
                        return Err(Error::Rejected(
                            "The headphones refused the connection change.",
                        ));
                    }
                }
            }
        } else if let Err(error @ (Error::Io(_) | Error::Cancelled)) = result {
            return Err(error);
        }
        self.verify(Query::peripheral(kind), |state| {
            state
                .multipoint
                .as_ref()
                .and_then(|list| list.devices.iter().find(|device| device.address == address))
                .is_some_and(|device| match action {
                    DeviceAction::Connect => device.slot != 0,
                    DeviceAction::Disconnect => device.slot == 0,
                    DeviceAction::SwitchAudio => device.playing,
                })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::NoiseMode;

    #[test]
    fn reconnect_backoff_is_bounded() {
        assert_eq!(retry_delay(0), Duration::from_secs(2));
        assert!(retry_delay(2) > retry_delay(1));
        assert_eq!(retry_delay(usize::MAX), Duration::from_secs(60));
    }

    #[test]
    fn reconnect_wakes_only_for_fresh_matching_link_or_system_events() {
        let now = Instant::now();
        let deadline = now + retry_delay(usize::MAX);
        let mut retry = Retry {
            headset: Headset {
                address: 1,
                connected: false,
            },
            deadline,
            accept_events_since: now,
        };
        let link = |address, connected, observed| {
            Command::LinkChanged(LinkChange {
                address,
                connected,
                observed,
            })
        };
        retry.wake(link(2, true, now));
        retry.wake(link(1, false, now));
        retry.wake(link(1, true, now - Duration::from_secs(1)));
        assert_eq!(retry.deadline, deadline);

        retry.wake(link(1, true, now));
        retry.wake(Command::Resume(now + Duration::from_millis(1)));
        assert_eq!(retry.deadline, now);

        retry.deadline = deadline;
        retry.wake(Command::RadioAvailable(now));
        assert_eq!(retry.deadline, now);
    }

    #[test]
    fn expected_transport_disconnects_are_quiet() {
        use windows_sys::Win32::Networking::WinSock::{WSAEACCES, WSAECONNRESET, WSAEDISCON};

        assert!(Error::LinkLost.is_link_loss());
        assert!(Error::from(io::Error::from(io::ErrorKind::UnexpectedEof)).is_link_loss());
        for code in [WSAECONNRESET, WSAEDISCON] {
            assert!(Error::from(io::Error::from_raw_os_error(code)).is_link_loss());
        }
        assert!(!Error::from(io::Error::from_raw_os_error(WSAEACCES)).is_link_loss());
    }

    #[test]
    fn worker_stops_promptly_and_joins() {
        let (tx, _events) = mpsc::channel();
        let mut worker = start(move |event| {
            let _ = tx.send(event);
        })
        .unwrap();
        let started = Instant::now();
        worker.stop();
        assert!(started.elapsed() < Duration::from_secs(1));
        assert!(worker.try_send(Command::Scan).is_err());
    }

    fn until(events: &Receiver<Event>, condition: impl Fn(&Event) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(25);
        while Instant::now() < deadline {
            match events.try_recv() {
                Ok(event) if condition(&event) => return,
                Ok(_) => {}
                Err(TryRecvError::Empty) => std::thread::sleep(Duration::from_millis(25)),
                Err(TryRecvError::Disconnected) => panic!("worker stopped unexpectedly"),
            }
        }
        panic!("timed out waiting for the worker");
    }

    fn reconnect(headset: Headset) {
        let (tx, events) = mpsc::channel();
        let mut worker = start(move |event| {
            let _ = tx.send(event);
        })
        .unwrap();
        worker.try_send(Command::Connect(headset)).unwrap();
        until(&events, |event| matches!(event, Event::Synced));
        worker.try_send(Command::Connect(headset)).unwrap();
        worker.try_send(Command::Scan).unwrap();
        until(&events, |event| {
            assert!(!matches!(event, Event::Error(_) | Event::Connecting { .. }));
            matches!(event, Event::Scanned(_))
        });
        worker
            .try_send(Command::Connect(Headset {
                address: headset.address ^ 1,
                ..headset
            }))
            .unwrap();
        until(&events, |event| matches!(event, Event::Error(_)));
        worker.try_send(Command::DropLink).unwrap();
        until(&events, |event| matches!(event, Event::Retrying(None)));
        until(&events, |event| {
            matches!(event, Event::Connecting { retry: true })
        });
        until(
            &events,
            |event| matches!(event, Event::State(state) if state.battery.is_some() && state.noise.is_some()),
        );
        until(&events, |event| matches!(event, Event::Synced));
        worker.try_send(Command::DropLink).unwrap();
        until(&events, |event| matches!(event, Event::Retrying(None)));
        worker.try_send(Command::Close).unwrap();
        until(&events, |event| matches!(event, Event::Closed(None)));
        worker
            .try_send(Command::LinkChanged(LinkChange {
                address: headset.address,
                connected: true,
                observed: Instant::now(),
            }))
            .unwrap();
        worker.try_send(Command::Resume(Instant::now())).unwrap();
        worker.try_send(Command::Scan).unwrap();
        assert!(
            matches!(
                events.recv_timeout(Duration::from_secs(2)).unwrap(),
                Event::Scanned(_)
            ),
            "system notifications must not reconnect an intentionally closed session"
        );
        worker.stop();
        eprintln!(
            "Active scan, duplicate connect, and automatic reconnection verified on the live headset."
        );
    }

    #[test]
    #[ignore = "requires a powered, paired WH-1000XM6"]
    fn live_headset() {
        let headsets = bluetooth::paired_headsets().expect("enumerate Windows Bluetooth devices");
        eprintln!("Windows found {} paired XM6 headset(s)", headsets.len());
        let headset = *headsets.first().expect("a paired WH-1000XM6");
        let cancelled = Arc::new(AtomicBool::new(false));
        let mut session =
            Session::open(headset, cancelled).unwrap_or_else(|error| panic!("{}", error.message()));
        eprintln!(
            "Firmware {}. T1 functions {:02x?}",
            session.state.firmware, session.capabilities
        );
        let mut reads = session.initial_reads();
        while let Some(query) = reads.pop_front() {
            session.read_initial(query, &mut reads).unwrap();
        }
        assert!(session.state.battery.is_some());
        assert!(session.state.noise.is_some());
        assert!(session.state.eq.is_some());
        assert!(session.state.multipoint.is_some());
        eprintln!(
            "General settings: {:?}. Local slot identified: {}",
            session.state.general_settings,
            session.state.controller_address.is_some_and(|local| {
                let address = bluetooth::address_text(local);
                session
                    .state
                    .multipoint
                    .as_ref()
                    .unwrap()
                    .devices
                    .iter()
                    .any(|device| device.address == address)
            })
        );

        if std::env::var_os("XM6_LIVE_WRITE").is_none() {
            drop(session);
            reconnect(headset);
            return;
        }
        let original_noise = session.state.noise.unwrap();
        let desired = if original_noise.mode == NoiseMode::Ambient {
            NoiseMode::Cancel
        } else {
            NoiseMode::Ambient
        };
        let changed = session.change(Change::Noise(NoiseChange::Mode(desired)));
        let next_noise = session.state.noise.unwrap();
        let level_test = if changed.is_ok()
            && desired == NoiseMode::Ambient
            && next_noise.auto.is_none_or(|(enabled, _)| !enabled)
        {
            let level = if next_noise.level >= 20 {
                19
            } else {
                next_noise.level.max(1) + 1
            };
            let changed = session.change(Change::Noise(NoiseChange::Level(level)));
            let reset = session.change(Change::Noise(NoiseChange::Level(next_noise.level)));
            Some((changed, reset))
        } else {
            None
        };
        let restored = session.change(Change::Noise(NoiseChange::Mode(original_noise.mode)));
        restored.expect("restore the original listening mode");
        changed.expect("change the listening mode");
        if let Some((changed, restored)) = level_test {
            restored.expect("restore the original ambient level");
            changed.expect("change the ambient level");
        }

        let original_eq = session.state.eq.clone().unwrap();
        let preset = if original_eq.preset == 0x30 {
            0x31
        } else {
            0x30
        };
        let changed = session.change(Change::Equalizer {
            preset,
            bands: None,
        });
        let bands = (original_eq.preset == protocol::CUSTOM_EQ)
            .then_some(original_eq.bands)
            .flatten();
        let restored = session.change(Change::Equalizer {
            preset: original_eq.preset,
            bands,
        });
        restored.expect("restore the original EQ");
        changed.expect("change the EQ preset");
        if let Some(mut custom) = original_eq.bands {
            custom[0] = if custom[0] == 6 { 5 } else { custom[0] + 1 };
            let changed = session.change(Change::Equalizer {
                preset: protocol::CUSTOM_EQ,
                bands: Some(custom),
            });
            let restored = session.change(Change::Equalizer {
                preset: original_eq.preset,
                bands,
            });
            restored.expect("restore the original EQ after trying a custom curve");
            changed.expect("apply a ten-band custom curve");
        }

        if let Some(original) = SwitchSetting::Dsee.read(&session.state) {
            let changed = session.change(Change::Switch(SwitchSetting::Dsee, !original));
            let restored = session.change(Change::Switch(SwitchSetting::Dsee, original));
            restored.expect("restore the original DSEE mode");
            changed.expect("change DSEE mode");
        }
        eprintln!(
            "Live noise control, EQ preset, custom EQ and DSEE writes were confirmed and restored."
        );
        drop(session);
        reconnect(headset);
    }
}
