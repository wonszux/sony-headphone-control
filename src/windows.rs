//! Win32 notification area, hotkeys and per-user startup registration.

use std::{ffi::OsStr, io, os::windows::ffi::OsStrExt, path::Path, ptr};

use gpui_kit::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::{
    Win32::{
        Foundation::{
            CloseHandle, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, GetLastError, HANDLE, HWND,
            LPARAM, LRESULT, POINT, RECT, WPARAM,
        },
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
            DeleteObject, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
        },
        Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW},
        System::{
            LibraryLoader::GetModuleHandleW,
            Registry::{
                HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW,
                RegOpenKeyExW, RegSetValueExW,
            },
            Threading::CreateMutexW,
        },
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Input::KeyboardAndMouse::{
                MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey,
            },
            Shell::{
                DefSubclassProc, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_INFO,
                NIIF_NOSOUND, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NIN_SELECT,
                NOTIFYICON_VERSION_4, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER, RemoveWindowSubclass,
                SetWindowSubclass, Shell_NotifyIconGetRect, Shell_NotifyIconW,
            },
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

use crate::{
    preferences::{BatteryAlert, Shortcut},
    protocol::{Battery, NoiseMode},
};

const CLASS: *const u16 = w!("Headphone Control Notification Window");
const ICON_ID: u32 = 1;
const ICON_MESSAGE: u32 = WM_APP + 1;
const OPEN_MESSAGE: u32 = WM_APP + 2;
const HIDE_MESSAGE: u32 = WM_APP + 3;
const STARTUP_NAME: *const u16 = w!("Headphone Control");
const KEYBOARD_SELECT: u32 = NIN_SELECT + 1;

pub(crate) enum Action {
    Flyout(Anchor),
    Open,
    Hide,
    RestoreTray,
    Resume,
    Noise(NoiseMode),
}

#[derive(Clone, Copy)]
pub(crate) struct Anchor {
    icon: RECT,
    work_area: RECT,
    scale: f32,
}

impl Anchor {
    fn for_icon(hwnd: HWND) -> Option<Self> {
        unsafe {
            let id = NOTIFYICONIDENTIFIER {
                cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
                hWnd: hwnd,
                uID: ICON_ID,
                ..Default::default()
            };
            let mut icon = RECT::default();
            if Shell_NotifyIconGetRect(&id, &mut icon) < 0 {
                let mut point = POINT::default();
                if GetCursorPos(&mut point) == 0 {
                    return None;
                }
                icon = RECT {
                    left: point.x,
                    right: point.x,
                    top: point.y,
                    bottom: point.y,
                };
            }
            let monitor = MonitorFromPoint(
                POINT {
                    x: icon.left,
                    y: icon.top,
                },
                MONITOR_DEFAULTTONEAREST,
            );
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(monitor, &mut info) == 0 {
                return None;
            }
            let (mut dpi_x, mut dpi_y) = (96, 96);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
            Some(Self {
                icon,
                work_area: info.rcWork,
                scale: dpi_x.max(96) as f32 / 96.0,
            })
        }
    }

    fn position(self, width: i32, height: i32) -> (i32, i32) {
        let area = self.work_area;
        let margin = (8.0 * self.scale).round() as i32;
        let min_x = area.left + margin;
        let max_x = (area.right - width - margin).max(min_x);
        let min_y = area.top + margin;
        let max_y = (area.bottom - height - margin).max(min_y);
        let x =
            (self.icon.left + (self.icon.right - self.icon.left - width) / 2).clamp(min_x, max_x);
        let above = self.icon.top - height - margin;
        let y = if above >= min_y {
            above
        } else {
            self.icon.bottom + margin
        };
        (x, y.clamp(min_y, max_y))
    }

    pub(crate) fn bounds(self, width: i32, height: i32) -> gpui_kit::Bounds<gpui_kit::Pixels> {
        use gpui_kit::{Bounds, point, px, size};
        let (x, y) = self.position(
            (width as f32 * self.scale).round() as i32,
            (height as f32 * self.scale).round() as i32,
        );
        Bounds::new(
            point(px(x as f32 / self.scale), px(y as f32 / self.scale)),
            size(px(width as f32), px(height as f32)),
        )
    }

    pub(crate) fn place(self, window: &Window) {
        if let Some(hwnd) = handle(window) {
            unsafe {
                let mut rect = RECT::default();
                if GetWindowRect(hwnd, &mut rect) != 0 {
                    let (x, y) = self.position(rect.right - rect.left, rect.bottom - rect.top);
                    SetWindowPos(hwnd, HWND_TOPMOST, x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
                }
            }
        }
    }
}

struct NativeEvents {
    sender: async_channel::Sender<Action>,
    taskbar_created: u32,
}

pub(crate) struct Tray {
    hwnd: HWND,
    _events: Box<NativeEvents>,
    _instance: Instance,
    icon: HICON,
    visible: bool,
    last: Option<(bool, Option<Battery>)>,
    shortcuts: [Shortcut; 3],
}

struct Instance(HANDLE);

impl Drop for Instance {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

impl Tray {
    /// Returns None after handing a second launch to the running application.
    pub(crate) fn new() -> io::Result<Option<(Self, async_channel::Receiver<Action>)>> {
        unsafe {
            let mutex = CreateMutexW(ptr::null(), 0, w!("Local\\HeadphoneControl-rfcomm"));
            let last_error = GetLastError();
            if mutex.is_null() {
                return Err(io::Error::from_raw_os_error(last_error as i32));
            }
            let instance = Instance(mutex);
            if last_error == ERROR_ALREADY_EXISTS {
                let hwnd = FindWindowW(CLASS, ptr::null());
                if !hwnd.is_null() {
                    PostMessageW(hwnd, OPEN_MESSAGE, 0, 0);
                }
                return Ok(None);
            }
            let hinstance = GetModuleHandleW(ptr::null());
            let class = WNDCLASSW {
                lpfnWndProc: Some(tray_procedure),
                hInstance: hinstance,
                lpszClassName: CLASS,
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return Err(io::Error::last_os_error());
            }
            let (sender, receiver) = async_channel::bounded(32);
            let mut events = Box::new(NativeEvents {
                sender,
                taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
            });
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                CLASS,
                w!("Headphone Control"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                ptr::null_mut(),
                ptr::null_mut(),
                hinstance,
                ptr::from_mut(&mut *events).cast(),
            );
            if hwnd.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(Some((
                Self {
                    hwnd,
                    _events: events,
                    _instance: instance,
                    icon: ptr::null_mut(),
                    visible: false,
                    last: None,
                    shortcuts: [Shortcut::Disabled; 3],
                },
                receiver,
            )))
        }
    }

    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: ICON_ID,
            ..Default::default()
        }
    }

    pub(crate) fn restore(&mut self) {
        self.visible = false;
        if let Some((connected, battery)) = self.last {
            self.update(connected, battery);
        }
    }

    pub(crate) fn available(&self) -> bool {
        self.visible
    }

    pub(crate) fn anchor(&self) -> Option<Anchor> {
        self.visible.then(|| Anchor::for_icon(self.hwnd)).flatten()
    }

    pub(crate) fn update(&mut self, connected: bool, battery: Option<Battery>) {
        if self.visible && self.last == Some((connected, battery)) {
            return;
        }
        self.last = Some((connected, battery));
        let icon = battery_icon(connected, battery);
        let mut data = self.data();
        data.uFlags = NIF_ICON | NIF_TIP | NIF_SHOWTIP | NIF_MESSAGE;
        data.hIcon = icon;
        data.uCallbackMessage = ICON_MESSAGE;
        let text = if let Some(battery) = battery {
            let suffix = if battery.charging == 1 {
                " · Charging"
            } else {
                ""
            };
            format!("WH-1000XM6 · {}%{suffix}", battery.level)
        } else if connected {
            "WH-1000XM6 · Connected".into()
        } else {
            "WH-1000XM6 · Disconnected".into()
        };
        copy_wide(&mut data.szTip, &text);
        unsafe {
            if self.visible && Shell_NotifyIconW(NIM_MODIFY, &data) == 0 {
                self.visible = false;
            }
            if !self.visible {
                self.visible = Shell_NotifyIconW(NIM_ADD, &data) != 0;
                if self.visible {
                    data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                    Shell_NotifyIconW(NIM_SETVERSION, &data);
                }
            }
            if !self.icon.is_null() {
                DestroyIcon(self.icon);
            }
        }
        self.icon = icon;
    }

    pub(crate) fn notify(&self, alert: BatteryAlert, sound: bool) {
        if !self.visible {
            return;
        }
        let mut data = self.data();
        let (title, body) = match alert {
            BatteryAlert::Low(level) => (
                "Headphone battery low",
                format!("WH-1000XM6 has {level}% battery left."),
            ),
            BatteryAlert::Full => ("Headphones charged", "WH-1000XM6 is fully charged.".into()),
        };
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = NIIF_INFO | if sound { 0 } else { NIIF_NOSOUND };
        copy_wide(&mut data.szInfoTitle, title);
        copy_wide(&mut data.szInfo, &body);
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
    }

    pub(crate) fn set_shortcuts(&mut self, shortcuts: [Shortcut; 3]) -> io::Result<()> {
        if shortcuts == self.shortcuts {
            return Ok(());
        }
        self.unregister_shortcuts();
        if let Err(error) = self.register_shortcuts(shortcuts) {
            self.unregister_shortcuts();
            if self.register_shortcuts(self.shortcuts).is_err() {
                self.unregister_shortcuts();
                self.shortcuts = [Shortcut::Disabled; 3];
            }
            return Err(error);
        }
        self.shortcuts = shortcuts;
        Ok(())
    }

    fn register_shortcuts(&self, shortcuts: [Shortcut; 3]) -> io::Result<()> {
        for (index, shortcut) in shortcuts.into_iter().enumerate() {
            let (modifiers, key) = match shortcut {
                Shortcut::Disabled => continue,
                Shortcut::ControlAlt1 => (MOD_CONTROL | MOD_ALT, 0x31),
                Shortcut::ControlAlt2 => (MOD_CONTROL | MOD_ALT, 0x32),
                Shortcut::ControlAlt3 => (MOD_CONTROL | MOD_ALT, 0x33),
                Shortcut::ControlShiftF9 => (MOD_CONTROL | MOD_SHIFT, 0x78),
                Shortcut::ControlShiftF10 => (MOD_CONTROL | MOD_SHIFT, 0x79),
                Shortcut::ControlShiftF11 => (MOD_CONTROL | MOD_SHIFT, 0x7a),
            };
            if unsafe { RegisterHotKey(self.hwnd, index as i32 + 1, modifiers | MOD_NOREPEAT, key) }
                == 0
            {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    }

    fn unregister_shortcuts(&self) {
        for id in 1..=3 {
            unsafe { UnregisterHotKey(self.hwnd, id) };
        }
    }

    pub(crate) fn set_minimize_to_tray(&self, window: &Window, enabled: bool) {
        if let Some(hwnd) = handle(window) {
            unsafe {
                if enabled {
                    SetWindowSubclass(hwnd, Some(main_subclass), 1, self.hwnd as usize);
                } else {
                    RemoveWindowSubclass(hwnd, Some(main_subclass), 1);
                }
            }
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.unregister_shortcuts();
        unsafe {
            if self.visible {
                Shell_NotifyIconW(NIM_DELETE, &self.data());
            }
            DestroyWindow(self.hwnd);
            if !self.icon.is_null() {
                DestroyIcon(self.icon);
            }
        }
    }
}

unsafe extern "system" fn tray_procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        if message == WM_NCCREATE {
            let create = lparam as *const CREATESTRUCTW;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, (*create).lpCreateParams as isize);
        }
        let events = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const NativeEvents;
        if let Some(events) = events.as_ref() {
            let action = match message {
                ICON_MESSAGE => match lparam as u32 & 0xffff {
                    NIN_SELECT | KEYBOARD_SELECT | WM_LBUTTONUP => {
                        Anchor::for_icon(hwnd).map(Action::Flyout)
                    }
                    WM_CONTEXTMENU | WM_RBUTTONUP => Some(Action::Open),
                    _ => None,
                },
                OPEN_MESSAGE => Some(Action::Open),
                HIDE_MESSAGE => Some(Action::Hide),
                WM_HOTKEY => [NoiseMode::Cancel, NoiseMode::Ambient, NoiseMode::Off]
                    .get(wparam.saturating_sub(1))
                    .copied()
                    .map(Action::Noise),
                WM_POWERBROADCAST if wparam == PBT_APMRESUMEAUTOMATIC as usize => {
                    Some(Action::Resume)
                }
                message if message == events.taskbar_created => Some(Action::RestoreTray),
                _ => None,
            };
            if let Some(action) = action {
                let _ = events.sender.try_send(action);
                return 1;
            }
        }
        DefWindowProcW(hwnd, message, wparam, lparam)
    }
}

unsafe extern "system" fn main_subclass(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    tray: usize,
) -> LRESULT {
    unsafe {
        if message == WM_SYSCOMMAND
            && wparam & 0xfff0 == SC_MINIMIZE as usize
            && PostMessageW(tray as HWND, HIDE_MESSAGE, 0, 0) != 0
        {
            return 0;
        }
        if message == WM_NCDESTROY {
            RemoveWindowSubclass(hwnd, Some(main_subclass), id);
        }
        DefSubclassProc(hwnd, message, wparam, lparam)
    }
}

fn handle(window: &Window) -> Option<HWND> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return None;
    };
    Some(handle.hwnd.get() as HWND)
}

pub(crate) fn activate(window: &Window) {
    if let Some(hwnd) = handle(window) {
        unsafe {
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }
        }
    }
    window.activate_window();
}

fn copy_wide(buffer: &mut [u16], text: &str) {
    let count = buffer.len().saturating_sub(1);
    for (out, value) in buffer[..count].iter_mut().zip(text.encode_utf16()) {
        *out = value;
    }
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain(std::iter::once(0)).collect()
}

pub(crate) fn replace_file(from: &Path, to: &Path) -> io::Result<()> {
    let result = unsafe {
        MoveFileExW(
            wide(from.as_os_str()).as_ptr(),
            wide(to.as_os_str()).as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

pub(crate) fn set_startup(enabled: bool) -> io::Result<()> {
    let executable = std::env::current_exe()?;
    let command = format!("\"{}\" --background", executable.display());
    let command = wide(OsStr::new(&command));
    unsafe {
        let mut key = ptr::null_mut();
        let status = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
            0,
            KEY_SET_VALUE,
            &mut key,
        );
        if !enabled && status == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        let status = if enabled {
            RegSetValueExW(
                key,
                STARTUP_NAME,
                0,
                REG_SZ,
                command.as_ptr().cast(),
                (command.len() * 2) as u32,
            )
        } else {
            RegDeleteValueW(key, STARTUP_NAME)
        };
        RegCloseKey(key);
        if status == 0 || (!enabled && status == ERROR_FILE_NOT_FOUND) {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(status as i32))
        }
    }
}

fn battery_icon(connected: bool, battery: Option<Battery>) -> HICON {
    const DIGITS: [[u8; 5]; 10] = [
        [7, 5, 5, 5, 7],
        [2, 6, 2, 2, 7],
        [7, 1, 7, 4, 7],
        [7, 1, 7, 1, 7],
        [5, 5, 7, 1, 1],
        [7, 4, 7, 1, 7],
        [7, 4, 7, 5, 7],
        [7, 1, 1, 1, 1],
        [7, 5, 7, 5, 7],
        [7, 5, 7, 1, 7],
    ];
    let mut pixels = [0u32; 32 * 32];
    let color = match battery {
        Some(Battery {
            charging: 1 | 3, ..
        }) => 0xff24744f,
        Some(Battery { level: 0..=10, .. }) => 0xffa43e3e,
        Some(_) if connected => 0xff34528b,
        _ => 0xff535865,
    };
    for y in 5..27 {
        for x in 2..30 {
            if (5..27).contains(&x) || (8..24).contains(&y) {
                pixels[y * 32 + x] = color;
            }
        }
    }
    if let Some(battery) = battery {
        let label = battery.level.to_string();
        let width = label.len() * 8 - 2;
        for (index, digit) in label.bytes().enumerate() {
            for (row, &bits) in DIGITS[usize::from(digit - b'0')].iter().enumerate() {
                for col in 0..3 {
                    if bits & (1 << (2 - col)) != 0 {
                        let x = (32 - width) / 2 + index * 8 + col * 2;
                        let y = 11 + row * 2;
                        for offset in [0, 1, 32, 33] {
                            pixels[y * 32 + x + offset] = 0xfff7f8ff;
                        }
                    }
                }
            }
        }
    } else {
        for y in 15..17 {
            for x in 11..21 {
                pixels[y * 32 + x] = 0xfff7f8ff;
            }
        }
    }
    unsafe {
        let mut bits = ptr::null_mut();
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: 32,
                biHeight: -32,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let bitmap = CreateDIBSection(
            ptr::null_mut(),
            &info,
            DIB_RGB_COLORS,
            &mut bits,
            ptr::null_mut(),
            0,
        );
        if bitmap.is_null() {
            return ptr::null_mut();
        }
        ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast(), pixels.len());
        let mask: [u8; 128] = [0; 128];
        let mask = CreateBitmap(32, 32, 1, 1, mask.as_ptr().cast());
        let icon = CreateIconIndirect(&ICONINFO {
            fIcon: 1,
            hbmMask: mask,
            hbmColor: bitmap,
            ..Default::default()
        });
        if !mask.is_null() {
            DeleteObject(mask);
        }
        DeleteObject(bitmap);
        icon
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flyout_position_stays_on_the_icons_screen() {
        let anchor = Anchor {
            icon: RECT {
                left: -45,
                top: 1040,
                right: -25,
                bottom: 1060,
            },
            work_area: RECT {
                left: -1920,
                top: 0,
                right: 0,
                bottom: 1040,
            },
            scale: 1.5,
        };
        let (x, y) = anchor.position(480, 360);
        assert_eq!(x + 480, -12);
        assert_eq!(y + 360, 1028);
    }
}
