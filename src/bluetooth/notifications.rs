use std::{
    mem::{offset_of, size_of},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr,
    time::Instant,
};

use windows_sys::{
    Win32::{
        Devices::Bluetooth::{
            BLUETOOTH_FIND_RADIO_PARAMS, BTH_HCI_EVENT_INFO, BluetoothFindFirstRadio,
            BluetoothFindNextRadio, BluetoothFindRadioClose, GUID_BLUETOOTH_HCI_EVENT,
            GUID_BTHPORT_DEVICE_INTERFACE, HCI_CONNECTION_TYPE_ACL,
        },
        Foundation::{HWND, LPARAM},
        UI::WindowsAndMessaging::*,
    },
    core::GUID,
};

#[derive(Clone, Copy)]
pub(crate) struct LinkChange {
    pub(crate) address: u64,
    pub(crate) connected: bool,
    pub(crate) observed: Instant,
}

pub(crate) enum RadioEvent {
    Link(LinkChange),
    Available,
}

struct Registration(HDEVNOTIFY);

impl Drop for Registration {
    fn drop(&mut self) {
        unsafe { UnregisterDeviceNotification(self.0) };
    }
}

struct Radio {
    registration: Registration,
    handle: Option<OwnedHandle>,
}

pub(crate) struct RadioNotifications {
    _interfaces: Option<Registration>,
    radios: Vec<Radio>,
}

impl RadioNotifications {
    pub(crate) fn new(hwnd: HWND) -> Self {
        // Interface notifications let us re-register when an adapter comes back.
        let filter = DEV_BROADCAST_DEVICEINTERFACE_W {
            dbcc_size: size_of::<DEV_BROADCAST_DEVICEINTERFACE_W>() as u32,
            dbcc_devicetype: DBT_DEVTYP_DEVICEINTERFACE,
            dbcc_classguid: GUID_BTHPORT_DEVICE_INTERFACE,
            ..Default::default()
        };
        let notification = unsafe {
            RegisterDeviceNotificationW(
                hwnd,
                ptr::from_ref(&filter).cast(),
                DEVICE_NOTIFY_WINDOW_HANDLE,
            )
        };
        let mut notifications = Self {
            _interfaces: (!notification.is_null()).then(|| Registration(notification)),
            radios: Vec::new(),
        };
        notifications.refresh(hwnd);
        notifications
    }

    pub(crate) fn refresh(&mut self, hwnd: HWND) {
        let options = BLUETOOTH_FIND_RADIO_PARAMS {
            dwSize: size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32,
        };
        let mut raw = ptr::null_mut();
        let search = unsafe { BluetoothFindFirstRadio(&options, &mut raw) };
        let mut radios = Vec::new();
        if !search.is_null() {
            loop {
                let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
                let filter = DEV_BROADCAST_HANDLE {
                    dbch_size: size_of::<DEV_BROADCAST_HANDLE>() as u32,
                    dbch_devicetype: DBT_DEVTYP_HANDLE,
                    dbch_handle: handle.as_raw_handle(),
                    ..Default::default()
                };
                let notification = unsafe {
                    RegisterDeviceNotificationW(
                        hwnd,
                        ptr::from_ref(&filter).cast(),
                        DEVICE_NOTIFY_WINDOW_HANDLE,
                    )
                };
                if !notification.is_null() {
                    radios.push(Radio {
                        registration: Registration(notification),
                        handle: Some(handle),
                    });
                }
                if unsafe { BluetoothFindNextRadio(search, &mut raw) } == 0 {
                    break;
                }
            }
            unsafe { BluetoothFindRadioClose(search) };
        }
        // A radio may be temporarily unavailable while Windows is resuming.
        // Keep existing registrations until a replacement is ready or PnP removes them.
        if !radios.is_empty() {
            self.radios = radios;
        }
    }

    /// lparam must be the device payload from a WM_DEVICECHANGE notification.
    pub(crate) unsafe fn on_device_change(
        &mut self,
        event: u32,
        lparam: LPARAM,
    ) -> Option<RadioEvent> {
        let ptr = lparam as *const u8;
        if ptr.is_null() {
            return None;
        }
        let header = unsafe { ptr.cast::<DEV_BROADCAST_HDR>().read_unaligned() };
        let size = header.dbch_size as usize;
        if header.dbch_devicetype == DBT_DEVTYP_DEVICEINTERFACE
            && event == DBT_DEVICEARRIVAL
            && size >= size_of::<DEV_BROADCAST_DEVICEINTERFACE_W>()
        {
            let interface = unsafe {
                ptr.cast::<DEV_BROADCAST_DEVICEINTERFACE_W>()
                    .read_unaligned()
            };
            if same_guid(interface.dbcc_classguid, GUID_BTHPORT_DEVICE_INTERFACE) {
                return Some(RadioEvent::Available);
            }
        }

        const DATA: usize = offset_of!(DEV_BROADCAST_HANDLE, dbch_data);
        if header.dbch_devicetype != DBT_DEVTYP_HANDLE || size < DATA {
            return None;
        }
        let notification = unsafe {
            ptr.add(offset_of!(DEV_BROADCAST_HANDLE, dbch_hdevnotify))
                .cast::<HDEVNOTIFY>()
                .read_unaligned()
        };
        let index = self
            .radios
            .iter()
            .position(|radio| radio.registration.0 == notification)?;

        match event {
            DBT_CUSTOMEVENT => {
                let guid = unsafe {
                    ptr.add(offset_of!(DEV_BROADCAST_HANDLE, dbch_eventguid))
                        .cast::<GUID>()
                        .read_unaligned()
                };
                if !same_guid(guid, GUID_BLUETOOTH_HCI_EVENT) {
                    return None;
                }
                let bytes = unsafe { std::slice::from_raw_parts(ptr.add(DATA), size - DATA) };
                acl_change(bytes, Instant::now()).map(RadioEvent::Link)
            }
            DBT_DEVICEQUERYREMOVE => {
                // Close before returning TRUE so we do not block PnP removal.
                self.radios[index].handle.take();
                None
            }
            DBT_DEVICEQUERYREMOVEFAILED => Some(RadioEvent::Available),
            DBT_DEVICEREMOVEPENDING | DBT_DEVICEREMOVECOMPLETE => {
                self.radios.swap_remove(index);
                None
            }
            _ => None,
        }
    }
}

fn same_guid(left: GUID, right: GUID) -> bool {
    left.data1 == right.data1
        && left.data2 == right.data2
        && left.data3 == right.data3
        && left.data4 == right.data4
}

fn acl_change(payload: &[u8], observed: Instant) -> Option<LinkChange> {
    // The byte array may be unaligned and its tail need not include C struct padding.
    let connection = *payload.get(offset_of!(BTH_HCI_EVENT_INFO, connectionType))?;
    let connected = *payload.get(offset_of!(BTH_HCI_EVENT_INFO, connected))? != 0;
    let address = u64::from_ne_bytes(payload[..size_of::<u64>()].try_into().ok()?);
    (u32::from(connection) == HCI_CONNECTION_TYPE_ACL && address != 0).then_some(LinkChange {
        address,
        connected,
        observed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_complete_classic_acl_events() {
        let address = 0x1234_5678_9abc_u64;
        let mut payload = address.to_ne_bytes().to_vec();
        payload.extend([HCI_CONNECTION_TYPE_ACL as u8, 1]);
        let now = Instant::now();
        let up = acl_change(&payload, now).unwrap();
        assert_eq!(up.address, address);
        assert!(up.connected);
        payload[9] = 0;
        assert!(!acl_change(&payload, now).unwrap().connected);
        assert!(acl_change(&payload[..9], now).is_none());
        payload[8] = 2; // SCO
        assert!(acl_change(&payload, now).is_none());
    }
}
