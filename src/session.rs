use std::{
    collections::VecDeque,
    io,
    time::{Duration, Instant},
};

use crate::{
    bluetooth::{self, Headset, Rfcomm},
    frame::{self, ACK, Decoder, Frame, TABLE_1, TABLE_2},
    protocol::{
        self, EQ, EQ_CAPABILITY, Equalizer, FIRMWARE, FUNCTIONS, FUNCTIONS_T2, GeneralSetting,
        MODEL, NoiseChange, PROTOCOL_INFO, Query, Setting, State,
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
    General(GeneralSetting, bool),
    Playback(u8),
    Device {
        address: String,
        action: DeviceAction,
    },
    RefreshDevices,
    PowerOff,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeviceAction {
    Connect,
    Disconnect,
    SwitchAudio,
}

pub(crate) enum Event {
    Scanned(Vec<Headset>),
    Ready,
    State(State),
    Synced,
    Finished(Option<String>),
    Closed(Option<String>),
}

pub(crate) fn start() -> io::Result<(
    async_channel::Sender<Command>,
    async_channel::Receiver<Event>,
)> {
    let (commands, inbox) = async_channel::bounded(8);
    let (outbox, events) = async_channel::unbounded();
    std::thread::Builder::new()
        .name("sony-rfcomm".into())
        .spawn(move || {
            while let Ok(command) = inbox.recv_blocking() {
                match command {
                    Command::Scan => {
                        if let Err(error) = scan(&outbox) {
                            let _ = outbox.send_blocking(Event::Closed(Some(format!(
                                "Windows couldn’t read paired Bluetooth devices. {error}"
                            ))));
                        }
                    }
                    Command::Connect(headset) => {
                        let result =
                            Session::open(headset).and_then(|mut link| link.run(&inbox, &outbox));
                        let _ = outbox.send_blocking(Event::Closed(
                            result.err().map(|error| error.message()),
                        ));
                    }
                    Command::Close | Command::Change(_) => {}
                }
            }
        })?;
    Ok((commands, events))
}

fn scan(events: &async_channel::Sender<Event>) -> io::Result<()> {
    let _ = events.send_blocking(Event::Scanned(bluetooth::paired_headsets()?));
    Ok(())
}

struct Session {
    io: Rfcomm,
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
    NoReply,
    Rejected(&'static str),
}

impl Error {
    fn message(self) -> String {
        match self {
            Self::Io(error) => match error.raw_os_error() {
                Some(10048 | 10056) => "The Sony control channel is busy. Close Sony Sound Connect or another controller, then retry.".into(),
                Some(10053 | 10054) => "The Sony control connection dropped.".into(),
                _ if error.kind() == io::ErrorKind::TimedOut => "Bluetooth didn’t connect. Check that the headphones are on and connected in Windows.".into(),
                _ => format!("Windows Bluetooth connection failed. {error}"),
            },
            Self::NoReply => "The headphones didn’t answer. Try again if another device is using the Sony control channel.".into(),
            Self::Rejected(message) => message.into(),
        }
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl Session {
    fn open(headset: Headset) -> Result<Self, Error> {
        match Self::open_once(headset) {
            Err(Error::NoReply) => {
                // A fresh RFCOMM socket can negotiate after the headset releases a previous controller.
                std::thread::sleep(Duration::from_millis(450));
                Self::open_once(headset)
            }
            result => result,
        }
    }

    fn open_once(headset: Headset) -> Result<Self, Error> {
        let mut link = Self {
            io: Rfcomm::open(headset)?,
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
        while self.next(Duration::ZERO)?.is_some() {}
        Ok(())
    }

    fn await_frame(
        &mut self,
        wait: Duration,
        matches: impl Fn(&Frame) -> bool,
    ) -> Result<Frame, Error> {
        let deadline = Instant::now() + wait;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(Error::NoReply);
            }
            if let Some(frame) = self.next(remaining)?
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
        commands: &async_channel::Receiver<Command>,
        events: &async_channel::Sender<Event>,
    ) -> Result<(), Error> {
        let _ = events.send_blocking(Event::Ready);
        let mut snapshot = State::default();
        let mut send_state = |state: &State| {
            if *state != snapshot {
                snapshot.clone_from(state);
                let _ = events.send_blocking(Event::State(snapshot.clone()));
            }
        };
        send_state(&self.state);
        let mut reads = self.initial_reads();
        let mut synced = false;
        let mut check_link = Instant::now() + BATTERY_INTERVAL;
        let mut missed_polls = 0;
        loop {
            match commands.try_recv() {
                Ok(Command::Close | Command::Connect(_))
                | Err(async_channel::TryRecvError::Closed) => return Ok(()),
                Ok(Command::Scan) => {
                    scan(events)?;
                }
                Ok(Command::Change(Change::PowerOff)) if self.state.power_off => {
                    match self.write(TABLE_1, &[0x24, 3, 1]) {
                        Ok(()) => return Ok(()),
                        Err(Error::Io(error)) if error.kind() == io::ErrorKind::ConnectionReset => {
                            return Ok(());
                        }
                        Err(error) => {
                            let _ = events.send_blocking(Event::Finished(Some(error.message())));
                        }
                    }
                }
                Ok(Command::Change(change)) => {
                    let error = match self.change(change) {
                        Err(Error::Io(error)) => return Err(Error::Io(error)),
                        Err(error) => Some(error.message()),
                        Ok(()) => None,
                    };
                    send_state(&self.state);
                    let _ = events.send_blocking(Event::Finished(error));
                }
                Err(async_channel::TryRecvError::Empty) => {
                    if let Some(query) = reads.pop_front() {
                        let payload = self.optional(query)?;
                        if query == FUNCTIONS_T2 {
                            let support = payload
                                .as_deref()
                                .and_then(protocol::functions)
                                .unwrap_or_default();
                            self.state.source_switch = support.contains(&0x31);
                            let kind = if support.contains(&0x32)
                                || support.contains(&0x33)
                                || support.is_empty()
                            {
                                2
                            } else {
                                0
                            };
                            if kind == 2 || support.contains(&0x30) {
                                reads.push_front(Query::peripheral(kind));
                            }
                            if support.contains(&0x42) || support.contains(&0x43) {
                                reads.push_back(Setting::GuidanceVolume.query());
                            }
                        } else if query.command == 0xd0
                            && self.state.general_slots.contains_key(&query.kind)
                        {
                            reads.push_front(Query::new(0xd6, query.kind));
                        }
                    } else if !synced {
                        synced = true;
                        let _ = events.send_blocking(Event::Synced);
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
            let remaining = notify_deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            self.next(remaining)?;
        }
        if confirmed(&self.state) {
            return Ok(());
        }
        for _ in 0..3 {
            // Some DSP settings report the previous value while transitioning.
            let _ = self.optional(query)?;
            if confirmed(&self.state) {
                return Ok(());
            }
            self.next(Duration::from_millis(180))?;
            if confirmed(&self.state) {
                return Ok(());
            }
        }
        Err(Error::Rejected(
            "The headphones didn’t confirm the requested change.",
        ))
    }

    fn change(&mut self, change: Change) -> Result<(), Error> {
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
            Change::Playback(control @ (1 | 2 | 3 | 7))
                if self
                    .state
                    .settings
                    .get(&Setting::Playback)
                    .is_some_and(|&(status, _)| status == 0) =>
            {
                self.write(TABLE_1, &[0xa4, 1, 0, control])?;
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
        } else if let Err(Error::Io(error)) = result {
            return Err(Error::Io(error));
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
    #[ignore = "requires a powered, paired WH-1000XM6"]
    fn live_headset() {
        let headsets = bluetooth::paired_headsets().expect("enumerate Windows Bluetooth devices");
        eprintln!("Windows found {} paired XM6 headset(s)", headsets.len());
        let mut session = Session::open(*headsets.first().expect("a paired WH-1000XM6"))
            .unwrap_or_else(|error| panic!("{}", error.message()));
        eprintln!(
            "Firmware {}. T1 functions {:02x?}",
            session.state.firmware, session.capabilities
        );
        let mut reads = session.initial_reads();
        while let Some(query) = reads.pop_front() {
            let reply = session.optional(query).unwrap();
            if query == FUNCTIONS_T2 {
                let support = reply
                    .as_deref()
                    .and_then(protocol::functions)
                    .unwrap_or_default();
                eprintln!("T2 functions {support:02x?}");
                let list = session.optional(Query::peripheral(2)).unwrap();
                eprintln!("Multipoint replied: {}", list.is_some());
                if support.contains(&0x42) {
                    reads.push_back(Setting::GuidanceVolume.query());
                }
            } else {
                eprintln!(
                    "table {:02x}, GET {:02x}/{:02x}: {:02x?}",
                    query.table, query.command, query.kind, reply
                );
                if query.command == 0xd0 && session.state.general_slots.contains_key(&query.kind) {
                    reads.push_front(Query::new(0xd6, query.kind));
                }
            }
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

        let (original_dsee, _) = session.state.settings[&Setting::Dsee];
        let changed = session.change(Change::Setting(
            Setting::Dsee,
            u8::from(original_dsee == 0),
            0,
        ));
        let restored = session.change(Change::Setting(Setting::Dsee, original_dsee, 0));
        restored.expect("restore the original DSEE mode");
        changed.expect("change DSEE mode");
        eprintln!(
            "Live noise control, EQ preset, custom EQ and DSEE writes were confirmed and restored."
        );
    }
}
