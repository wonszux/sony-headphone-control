use std::{
    io,
    mem::size_of,
    ptr,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Devices::Bluetooth::{
            AF_BTH, BLUETOOTH_DEVICE_INFO, BLUETOOTH_DEVICE_SEARCH_PARAMS, BTHPROTO_RFCOMM,
            BluetoothFindDeviceClose, BluetoothFindFirstDevice, BluetoothFindNextDevice,
            HBLUETOOTH_DEVICE_FIND, SO_BTH_AUTHENTICATE, SO_BTH_ENCRYPT, SOCKADDR_BTH, SOL_RFCOMM,
        },
        Foundation::{ERROR_NO_MORE_ITEMS, GetLastError},
        Networking::WinSock::*,
    },
    core::GUID,
};

mod notifications;

pub(crate) use notifications::{LinkChange, RadioEvent, RadioNotifications};

const SONY_CONTROL: GUID = GUID::from_u128(0x956c7b26_d49a_4ba8_b03f_b17d393cb6e2);
const _: () = assert!(size_of::<SOCKADDR_BTH>() == 30);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Headset {
    pub(crate) address: u64,
    pub(crate) connected: bool,
}

pub(crate) fn address_text(address: u64) -> String {
    address.to_be_bytes()[2..]
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

struct DeviceSearch(HBLUETOOTH_DEVICE_FIND);

impl Drop for DeviceSearch {
    fn drop(&mut self) {
        unsafe { BluetoothFindDeviceClose(self.0) };
    }
}

pub(crate) fn paired_headsets() -> io::Result<Vec<Headset>> {
    let search = BLUETOOTH_DEVICE_SEARCH_PARAMS {
        dwSize: size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
        fReturnAuthenticated: 1,
        ..Default::default()
    };
    let mut device = BLUETOOTH_DEVICE_INFO {
        dwSize: size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
        ..Default::default()
    };
    let find = unsafe { BluetoothFindFirstDevice(&search, &mut device) };
    if find.is_null() {
        let error = unsafe { GetLastError() };
        return if error == ERROR_NO_MORE_ITEMS {
            Ok(Vec::new())
        } else {
            Err(io::Error::from_raw_os_error(error as i32))
        };
    }
    let find = DeviceSearch(find);
    let mut headsets = Vec::new();
    loop {
        let end = device
            .szName
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(device.szName.len());
        if String::from_utf16_lossy(&device.szName[..end]).eq_ignore_ascii_case("WH-1000XM6") {
            headsets.push(Headset {
                address: unsafe { device.Address.Anonymous.ullLong },
                connected: device.fConnected != 0,
            });
        }
        if unsafe { BluetoothFindNextDevice(find.0, &mut device) } == 0 {
            let error = unsafe { GetLastError() };
            if error != ERROR_NO_MORE_ITEMS {
                return Err(io::Error::from_raw_os_error(error as i32));
            }
            break;
        }
    }
    headsets.sort_unstable_by_key(|headset| (!headset.connected, headset.address));
    headsets.dedup_by_key(|headset| headset.address);
    Ok(headsets)
}

struct Winsock;

impl Winsock {
    fn new() -> io::Result<Self> {
        let mut data = WSADATA::default();
        let result = unsafe { WSAStartup(0x0202, &mut data) };
        if result == 0 {
            Ok(Self)
        } else {
            Err(io::Error::from_raw_os_error(result))
        }
    }
}

impl Drop for Winsock {
    fn drop(&mut self) {
        unsafe { WSACleanup() };
    }
}

pub(crate) struct Rfcomm {
    socket: SOCKET,
    _winsock: Winsock,
}

impl Drop for Rfcomm {
    fn drop(&mut self) {
        unsafe { closesocket(self.socket) };
    }
}

fn socket_error() -> io::Error {
    io::Error::from_raw_os_error(unsafe { WSAGetLastError() })
}

fn checked(result: i32) -> io::Result<i32> {
    if result == SOCKET_ERROR {
        Err(socket_error())
    } else {
        Ok(result)
    }
}

fn timed_out() -> io::Error {
    io::ErrorKind::TimedOut.into()
}

fn interrupted() -> io::Error {
    io::ErrorKind::Interrupted.into()
}

pub(crate) fn link_unavailable(error: &io::Error) -> bool {
    match error.raw_os_error() {
        Some(code) => matches!(
            code,
            WSAENETDOWN
                | WSAENETUNREACH
                | WSAENETRESET
                | WSAECONNABORTED
                | WSAECONNRESET
                | WSAENOTCONN
                | WSAESHUTDOWN
                | WSAETIMEDOUT
                | WSAEHOSTDOWN
                | WSAEHOSTUNREACH
                | WSAEDISCON
                | WSAEADDRNOTAVAIL
                | WSAEINVAL
        ),
        None => matches!(
            error.kind(),
            io::ErrorKind::UnexpectedEof
                | io::ErrorKind::TimedOut
                | io::ErrorKind::ConnectionAborted
        ),
    }
}

impl Rfcomm {
    pub(crate) fn open(headset: Headset, cancelled: &AtomicBool) -> io::Result<Self> {
        if cancelled.load(Ordering::Acquire) {
            return Err(interrupted());
        }
        let winsock = Winsock::new()?;
        let socket = unsafe { socket(i32::from(AF_BTH), SOCK_STREAM, BTHPROTO_RFCOMM as i32) };
        if socket == INVALID_SOCKET {
            return Err(socket_error());
        }
        let connection = Self {
            socket,
            _winsock: winsock,
        };
        checked(unsafe { ioctlsocket(socket, FIONBIO, &mut 1) })?;
        for option in [SO_BTH_AUTHENTICATE, SO_BTH_ENCRYPT] {
            checked(unsafe {
                setsockopt(
                    socket,
                    SOL_RFCOMM as i32,
                    option as i32,
                    1u32.to_ne_bytes().as_ptr(),
                    size_of::<u32>() as i32,
                )
            })?;
        }
        let address = SOCKADDR_BTH {
            addressFamily: AF_BTH,
            btAddr: headset.address,
            serviceClassId: SONY_CONTROL,
            port: 0, // Resolve only the Sony control service through SDP.
        };
        if let Err(error) = checked(unsafe {
            connect(
                socket,
                ptr::from_ref(&address).cast(),
                size_of::<SOCKADDR_BTH>() as i32,
            )
        }) {
            match error.raw_os_error() {
                Some(WSAEWOULDBLOCK | WSAEINPROGRESS) => {}
                _ => return Err(error),
            }
            let deadline = Instant::now() + Duration::from_secs(8);
            loop {
                if cancelled.load(Ordering::Acquire) {
                    return Err(interrupted());
                }
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(timed_out());
                }
                let slice = remaining.min(Duration::from_millis(120));
                if connection.ready(false, slice)? {
                    break;
                }
            }
        }
        Ok(connection)
    }

    pub(crate) fn local_address(&self) -> Option<u64> {
        let mut address: SOCKADDR_BTH = unsafe { std::mem::zeroed() };
        let mut len = size_of::<SOCKADDR_BTH>() as i32;
        checked(unsafe { getsockname(self.socket, ptr::from_mut(&mut address).cast(), &mut len) })
            .ok()?;
        (address.btAddr != 0).then_some(address.btAddr)
    }

    fn ready(&self, read: bool, wait: Duration) -> io::Result<bool> {
        let mut active = FD_SET {
            fd_count: 1,
            ..FD_SET::default()
        };
        active.fd_array[0] = self.socket;
        let mut failure = active;
        let timeout = TIMEVAL {
            tv_sec: wait.as_secs() as i32,
            tv_usec: wait.subsec_micros() as i32,
        };
        let (reads, writes) = if read {
            (ptr::from_mut(&mut active), ptr::null_mut())
        } else {
            (ptr::null_mut(), ptr::from_mut(&mut active))
        };
        let count = checked(unsafe { select(0, reads, writes, &mut failure, &timeout) })?;
        if failure.fd_count > 0 {
            let mut error = 0i32;
            let mut len = size_of::<i32>() as i32;
            checked(unsafe {
                getsockopt(
                    self.socket,
                    SOL_SOCKET,
                    SO_ERROR,
                    ptr::from_mut(&mut error).cast(),
                    &mut len,
                )
            })?;
            if error != 0 {
                return Err(io::Error::from_raw_os_error(error));
            }
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
        Ok(count > 0)
    }

    pub(crate) fn read(&self, buffer: &mut [u8], wait: Duration) -> io::Result<usize> {
        if !self.ready(true, wait)? {
            return Ok(0);
        }
        match checked(unsafe { recv(self.socket, buffer.as_mut_ptr(), buffer.len() as i32, 0) }) {
            Ok(0) => Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(size) => Ok(size as usize),
            Err(error) if error.raw_os_error() == Some(WSAEWOULDBLOCK) => Ok(0),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn write(&self, mut bytes: &[u8]) -> io::Result<()> {
        let deadline = Instant::now() + Duration::from_secs(2);
        while !bytes.is_empty() {
            match checked(unsafe { send(self.socket, bytes.as_ptr(), bytes.len() as i32, 0) }) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(written) => bytes = &bytes[written as usize..],
                Err(error) if error.raw_os_error() == Some(WSAEWOULDBLOCK) => {
                    if !self.ready(false, deadline.saturating_duration_since(Instant::now()))? {
                        return Err(timed_out());
                    }
                }
                Err(error) => return Err(error),
            }
            if !bytes.is_empty() && Instant::now() >= deadline {
                return Err(timed_out());
            }
        }
        Ok(())
    }
}
