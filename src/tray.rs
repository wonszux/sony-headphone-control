//! Win32 notification area, global hotkeys, raw outside-click detection, and shell events.
//! Tray event routing & outside-click handling adapted from Sonago (MIT License). See NOTICE.

mod desktop;
mod icon;

pub(crate) use desktop::{
    InstanceGuard, PlacementTarget, anchor, placement, replace_file, set_startup, single_instance,
};

use std::{
    cell::{Cell, RefCell},
    io,
    mem::size_of,
    ptr,
};

use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::PtInRect,
        System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentProcessId},
        UI::{
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
                RegisterHotKey, UnregisterHotKey, VK_F1, VK_LBUTTON,
            },
            Input::{
                GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RAWMOUSE,
                RID_INPUT, RIDEV_INPUTSINK, RIDEV_REMOVE, RIM_TYPEMOUSE, RegisterRawInputDevices,
            },
            Shell::{
                NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_REALTIME, NIF_SHOWTIP, NIF_TIP, NIIF_INFO,
                NIIF_NOSOUND, NIIF_RESPECT_QUIET_TIME, NIM_ADD, NIM_DELETE, NIM_MODIFY,
                NIM_SETFOCUS, NIM_SETVERSION, NIN_BALLOONUSERCLICK, NIN_SELECT,
                NOTIFYICON_VERSION_4, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER,
                Shell_NotifyIconGetRect, Shell_NotifyIconW,
            },
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

use crate::{
    Result,
    bluetooth::{RadioEvent, RadioNotifications},
    protocol::{Battery, NoiseMode},
};

pub(crate) const WINDOW_CLASS: *const u16 = w!("Headphone Control Notification Window");
pub(crate) const OPEN_MESSAGE: u32 = WM_APP + 2;

const TRAY_MESSAGE: u32 = WM_APP + 1;
const TRAY_ICON_ID: u32 = 1;
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
const RI_MOUSE_LEFT_BUTTON_DOWN: u32 = 0x0001;
const RI_MOUSE_RIGHT_BUTTON_DOWN: u32 = 0x0004;
const RI_MOUSE_MIDDLE_BUTTON_DOWN: u32 = 0x0010;

pub(crate) enum TrayEvent {
    Toggle { activate: bool, anchor: RECT },
    OutsideClick,
    ContextMenu(RECT),
    OpenMain,
    Noise(NoiseMode),
    Resume,
    Bluetooth(RadioEvent),
    Restore,
    ThemeChanged,
    LayoutChanged,
    Quit,
}

thread_local! {
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
    static TRAY_CLICK: Cell<TrayClick> = const { Cell::new(TrayClick::new()) };
    static RADIOS: RefCell<Option<RadioNotifications>> = const { RefCell::new(None) };
}

#[derive(Clone, Copy)]
struct TrayClick {
    suppress_release: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum ClickAction {
    Toggle { activate: bool },
    OpenMain,
    ContextMenu,
}

impl TrayClick {
    const fn new() -> Self {
        Self {
            suppress_release: false,
        }
    }

    fn on_message(&mut self, notification: u32) -> Option<ClickAction> {
        match notification {
            WM_LBUTTONDOWN => {
                self.suppress_release = false;
                None
            }
            WM_LBUTTONDBLCLK => {
                self.suppress_release = true;
                Some(ClickAction::OpenMain)
            }
            WM_LBUTTONUP if !std::mem::take(&mut self.suppress_release) => {
                Some(ClickAction::Toggle { activate: false })
            }
            NIN_KEYSELECT => Some(ClickAction::Toggle { activate: true }),
            WM_CONTEXTMENU => Some(ClickAction::ContextMenu),
            NIN_BALLOONUSERCLICK => Some(ClickAction::OpenMain),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct TrayVisualState {
    connected: bool,
    battery: Option<Battery>,
    noise: Option<NoiseMode>,
    light_taskbar: bool,
    icon_size: i32,
}

pub(crate) struct Tray {
    pub(crate) hwnd: HWND,
    icon_handle: HICON,
    owns_icon: bool,
    visible: bool,
    last: Option<TrayVisualState>,
    shortcuts: [Option<Shortcut>; 3],
}

impl Tray {
    pub(crate) fn new() -> Result<Self> {
        unsafe {
            let instance = GetModuleHandleW(ptr::null());
            let wc = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                lpszClassName: WINDOW_CLASS,
                ..Default::default()
            };
            // Ignore ERROR_CLASS_ALREADY_EXISTS if recreated in tests.
            if RegisterClassW(&wc) == 0 {
                let err = io::Error::last_os_error();
                if err.raw_os_error() != Some(1410) {
                    return Err(err.into());
                }
            }
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                WINDOW_CLASS,
                w!("Headphone Control"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                ptr::null_mut(),
                ptr::null_mut(),
                instance,
                ptr::null(),
            );
            if hwnd.is_null() {
                return Err(io::Error::last_os_error().into());
            }
            TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
            TRAY_CLICK.set(TrayClick::new());
            RADIOS.set(Some(RadioNotifications::new(hwnd)));
            let mut tray = Self {
                hwnd,
                icon_handle: ptr::null_mut(),
                owns_icon: false,
                visible: false,
                last: None,
                shortcuts: [None, None, None],
            };
            tray.update(false, None, None);
            Ok(tray)
        }
    }

    fn base_data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: TRAY_ICON_ID,
            ..Default::default()
        }
    }

    pub(crate) fn restore(&mut self) {
        TRAY_CLICK.set(TrayClick::new());
        self.visible = false;
        if let Some(last) = self.last {
            self.update(last.connected, last.battery, last.noise);
        } else {
            self.update(false, None, None);
        }
    }

    pub(crate) fn refresh_radios(&self) {
        RADIOS.with_borrow_mut(|radios| {
            if let Some(radios) = radios {
                radios.refresh(self.hwnd);
            }
        });
    }

    pub(crate) fn refresh_appearance(&mut self) {
        if let Some(last) = self.last {
            self.update(last.connected, last.battery, last.noise);
        }
    }

    pub(crate) fn rect(&self) -> Option<RECT> {
        icon_rect(self.hwnd)
    }

    pub(crate) fn focus(&self) {
        let data = self.base_data();
        unsafe { Shell_NotifyIconW(NIM_SETFOCUS, &data) };
    }

    pub(crate) fn watch_outside_clicks(&self, watch: bool) -> bool {
        let device = RAWINPUTDEVICE {
            usUsagePage: 1, // Generic Desktop
            usUsage: 2,     // Mouse
            dwFlags: if watch { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
            hwndTarget: if watch { self.hwnd } else { ptr::null_mut() },
        };
        unsafe { RegisterRawInputDevices(&device, 1, size_of::<RAWINPUTDEVICE>() as u32) != 0 }
    }

    pub(crate) fn update(
        &mut self,
        connected: bool,
        battery: Option<Battery>,
        noise: Option<NoiseMode>,
    ) {
        let light_taskbar = icon::taskbar_uses_light_theme();
        let icon_size = icon::tray_icon_size(self.rect());
        let next = TrayVisualState {
            connected,
            battery,
            noise,
            light_taskbar,
            icon_size,
        };
        if self.visible && self.last == Some(next) {
            return;
        }
        self.last = Some(next);
        let (hicon, owns_icon) = icon::render_icon(icon_size, connected, battery, light_taskbar);
        let mut data = self.base_data();
        data.uFlags = NIF_ICON | NIF_TIP | NIF_SHOWTIP | NIF_MESSAGE;
        data.hIcon = hicon;
        data.uCallbackMessage = TRAY_MESSAGE;

        let mut parts = vec!["WH-1000XM6".to_owned()];
        if let Some(battery) = battery {
            if battery.charging == 1 {
                parts.push(format!("{}% · Charging", battery.level));
            } else {
                parts.push(format!("{}%", battery.level));
            }
        } else if connected {
            parts.push("Connected".into());
        } else {
            parts.push("Disconnected".into());
        }
        if connected && let Some(mode) = noise {
            let mode_label = match mode {
                NoiseMode::Cancel => "ANC",
                NoiseMode::Ambient => "Ambient Sound",
                NoiseMode::Off => "Off",
            };
            parts.push(mode_label.into());
        }
        copy_text(&mut data.szTip, &parts.join(" · "));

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
            if self.owns_icon && !self.icon_handle.is_null() {
                DestroyIcon(self.icon_handle);
            }
        }
        self.icon_handle = hicon;
        self.owns_icon = owns_icon;
    }

    pub(crate) fn notify_balloon(&self, title: &str, body: &str, sound: bool) {
        if !self.visible {
            return;
        }
        let mut data = self.base_data();
        data.uFlags = NIF_INFO | NIF_REALTIME;
        data.dwInfoFlags =
            NIIF_INFO | NIIF_RESPECT_QUIET_TIME | if sound { 0 } else { NIIF_NOSOUND };
        copy_text(&mut data.szInfoTitle, title);
        copy_text(&mut data.szInfo, body);
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
    }

    pub(crate) fn set_shortcuts(&mut self, texts: &[String; 3]) -> Result<()> {
        let parsed = [
            Shortcut::parse(&texts[0])?,
            Shortcut::parse(&texts[1])?,
            Shortcut::parse(&texts[2])?,
        ];
        // Reject duplicate non-empty shortcuts before touching OS registrations.
        for i in 0..3 {
            if let Some(a) = parsed[i] {
                for b in parsed.iter().skip(i + 1).flatten() {
                    if a == *b {
                        return Err("Each global shortcut must be unique.".into());
                    }
                }
            }
        }
        if parsed == self.shortcuts {
            return Ok(());
        }
        self.unregister_shortcuts();
        if let Err(error) = self.register_shortcuts(&parsed) {
            self.unregister_shortcuts();
            if self.register_shortcuts(&self.shortcuts).is_err() {
                self.unregister_shortcuts();
                self.shortcuts = [None, None, None];
            }
            return Err(error);
        }
        self.shortcuts = parsed;
        Ok(())
    }

    fn register_shortcuts(&self, shortcuts: &[Option<Shortcut>; 3]) -> Result<()> {
        for (index, shortcut) in shortcuts.iter().enumerate() {
            let Some(shortcut) = shortcut else {
                continue;
            };
            if unsafe {
                RegisterHotKey(
                    self.hwnd,
                    index as i32 + 1,
                    shortcut.modifiers | MOD_NOREPEAT,
                    shortcut.vk,
                )
            } == 0
            {
                let err = io::Error::last_os_error();
                return Err(format!(
                    "The shortcut is unavailable or already in use by another app. ({err})"
                )
                .into());
            }
        }
        Ok(())
    }

    fn unregister_shortcuts(&self) {
        for id in 1..=3 {
            unsafe { UnregisterHotKey(self.hwnd, id) };
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        drop(RADIOS.take());
        let _ = self.watch_outside_clicks(false);
        self.unregister_shortcuts();
        unsafe {
            if self.visible {
                Shell_NotifyIconW(NIM_DELETE, &self.base_data());
            }
            DestroyWindow(self.hwnd);
            if self.owns_icon && !self.icon_handle.is_null() {
                DestroyIcon(self.icon_handle);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shortcut {
    modifiers: u32,
    vk: u32,
}

impl Shortcut {
    pub(crate) fn parse(text: &str) -> Result<Option<Self>> {
        if text.trim().is_empty() {
            return Ok(None);
        }
        let invalid =
            "Use Ctrl, Alt, Shift, or Win with A–Z, 0–9, or F1–F12. Leave blank to disable.";
        let mut parts = text.split('+').map(|part| part.trim().to_ascii_uppercase());
        let key = parts.next_back().unwrap_or_default();
        let mut modifiers = 0u32;
        for part in parts {
            let modifier = match part.as_str() {
                "CTRL" | "CONTROL" => MOD_CONTROL,
                "ALT" => MOD_ALT,
                "SHIFT" => MOD_SHIFT,
                "WIN" => MOD_WIN,
                _ => return Err(invalid.into()),
            };
            if modifiers & modifier != 0 {
                return Err(invalid.into());
            }
            modifiers |= modifier;
        }
        let vk = match key.as_bytes() {
            [ch @ (b'A'..=b'Z' | b'0'..=b'9')] if modifiers != 0 => u32::from(*ch),
            _ => key
                .strip_prefix('F')
                .and_then(|value| value.parse::<u32>().ok())
                .filter(|number| (1..=12).contains(number))
                .map(|number| u32::from(VK_F1) + number - 1)
                .ok_or(invalid)?,
        };
        Ok(Some(Self { modifiers, vk }))
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let event = match message {
        WM_INPUT => {
            if raw_outside_click(hwnd, lparam) {
                crate::app::tray_event(TrayEvent::OutsideClick);
            }
            return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
        }
        WM_HOTKEY => {
            let Some(&mode) = [NoiseMode::Cancel, NoiseMode::Ambient, NoiseMode::Off]
                .get(wparam.saturating_sub(1))
            else {
                return 0;
            };
            TrayEvent::Noise(mode)
        }
        OPEN_MESSAGE => TrayEvent::OpenMain,
        TRAY_MESSAGE => {
            if (lparam as u32 >> 16) != TRAY_ICON_ID {
                return 0;
            }
            let mut click = TRAY_CLICK.get();
            let action = click.on_message(lparam as u32 & 0xffff);
            TRAY_CLICK.set(click);
            match action {
                Some(ClickAction::Toggle { activate }) => TrayEvent::Toggle {
                    activate,
                    anchor: anchor(icon_rect(hwnd)),
                },
                Some(ClickAction::OpenMain) => TrayEvent::OpenMain,
                Some(ClickAction::ContextMenu) => TrayEvent::ContextMenu(anchor(icon_rect(hwnd))),
                None => return 0,
            }
        }
        WM_DEVICECHANGE
            if matches!(
                wparam as u32,
                DBT_CUSTOMEVENT
                    | DBT_DEVICEARRIVAL
                    | DBT_DEVICEQUERYREMOVE
                    | DBT_DEVICEQUERYREMOVEFAILED
                    | DBT_DEVICEREMOVEPENDING
                    | DBT_DEVICEREMOVECOMPLETE
            ) =>
        {
            let event = RADIOS.with(|radios| {
                let mut radios = radios.try_borrow_mut().ok()?;
                unsafe { radios.as_mut()?.on_device_change(wparam as u32, lparam) }
            });
            if let Some(event) = event {
                crate::app::tray_event(TrayEvent::Bluetooth(event));
            }
            return 1;
        }
        WM_CLOSE => TrayEvent::Quit,
        WM_DISPLAYCHANGE => TrayEvent::LayoutChanged,
        WM_SETTINGCHANGE => {
            if wparam == SPI_SETWORKAREA as usize {
                TrayEvent::LayoutChanged
            } else if is_theme_setting_change(lparam) {
                TrayEvent::ThemeChanged
            } else {
                return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
            }
        }
        WM_POWERBROADCAST if wparam == PBT_APMRESUMEAUTOMATIC as usize => TrayEvent::Resume,
        id if id != 0 && id == TASKBAR_CREATED.get() => TrayEvent::Restore,
        _ => return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    };

    if matches!(
        event,
        TrayEvent::Toggle { activate: true, .. } | TrayEvent::ContextMenu(_) | TrayEvent::OpenMain
    ) {
        let mut foreground_process = 0u32;
        unsafe {
            GetWindowThreadProcessId(GetForegroundWindow(), &mut foreground_process);
            if foreground_process != GetCurrentProcessId() {
                SetForegroundWindow(hwnd);
            }
        }
    }

    crate::app::tray_event(event);
    if message == WM_POWERBROADCAST { 1 } else { 0 }
}

fn icon_rect(hwnd: HWND) -> Option<RECT> {
    let id = NOTIFYICONIDENTIFIER {
        cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_ID,
        ..Default::default()
    };
    let mut rect = RECT::default();
    (unsafe { Shell_NotifyIconGetRect(&id, &mut rect) } >= 0).then_some(rect)
}

pub(crate) fn over_icon(hwnd: HWND, point: POINT) -> bool {
    icon_rect(hwnd).is_some_and(|rect| unsafe { PtInRect(&rect, point) != 0 })
}

fn raw_outside_click(tray: HWND, lparam: LPARAM) -> bool {
    let mut input: RAWINPUT = unsafe { std::mem::zeroed() };
    let mut size = size_of::<RAWINPUT>() as u32;
    let read = unsafe {
        GetRawInputData(
            lparam as HRAWINPUT,
            RID_INPUT,
            ptr::from_mut(&mut input).cast(),
            &mut size,
            size_of::<RAWINPUTHEADER>() as u32,
        )
    };
    if read == u32::MAX || read < size_of::<RAWINPUTHEADER>() as u32 {
        return false;
    }
    if input.header.dwType != RIM_TYPEMOUSE {
        return false;
    }
    outside_click(tray, unsafe { input.data.mouse })
}

fn outside_click(tray: HWND, mouse: RAWMOUSE) -> bool {
    let buttons =
        RI_MOUSE_LEFT_BUTTON_DOWN | RI_MOUSE_RIGHT_BUTTON_DOWN | RI_MOUSE_MIDDLE_BUTTON_DOWN;
    if u32::from(unsafe { mouse.Anonymous.Anonymous.usButtonFlags }) & buttons == 0 {
        return false;
    }
    let pos = unsafe { GetMessagePos() };
    let point = POINT {
        x: i32::from(pos as i16),
        y: i32::from((pos >> 16) as i16),
    };
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(WindowFromPoint(point), &mut pid) };
    pid != unsafe { GetCurrentProcessId() } && !over_icon(tray, point)
}

fn copy_text<const N: usize>(output: &mut [u16; N], text: &str) {
    let mut index = 0;
    for character in text.chars() {
        if index + character.len_utf16() >= N {
            break;
        }
        index += character.encode_utf16(&mut output[index..]).len();
    }
    output[index..].fill(0);
}

pub(crate) fn cursor() -> POINT {
    let mut point = POINT::default();
    unsafe { GetCursorPos(&mut point) };
    point
}

pub(crate) fn left_button_down() -> bool {
    unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON)) < 0 }
}

fn is_theme_setting_change(lparam: LPARAM) -> bool {
    if lparam == 0 {
        return true;
    }
    const TARGET: &[u16] = &[
        b'I' as u16,
        b'm' as u16,
        b'm' as u16,
        b'e' as u16,
        b'r' as u16,
        b's' as u16,
        b'i' as u16,
        b'v' as u16,
        b'e' as u16,
        b'C' as u16,
        b'o' as u16,
        b'l' as u16,
        b'o' as u16,
        b'r' as u16,
        b'S' as u16,
        b'e' as u16,
        b't' as u16,
    ];
    let ptr = lparam as *const u16;
    for (idx, &expected) in TARGET.iter().enumerate() {
        if unsafe { *ptr.add(idx) } != expected {
            return false;
        }
    }
    unsafe { *ptr.add(TARGET.len()) == 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn double_click_swallows_its_trailing_release() {
        let mut click = TrayClick::new();
        assert_eq!(click.on_message(WM_LBUTTONDOWN), None);
        assert_eq!(
            click.on_message(WM_LBUTTONUP),
            Some(ClickAction::Toggle { activate: false })
        );
        assert_eq!(
            click.on_message(WM_LBUTTONDBLCLK),
            Some(ClickAction::OpenMain)
        );
        assert_eq!(click.on_message(NIN_SELECT), None);
        assert_eq!(click.on_message(WM_LBUTTONUP), None);
        assert_eq!(click.on_message(WM_LBUTTONDOWN), None);
        assert_eq!(
            click.on_message(WM_LBUTTONUP),
            Some(ClickAction::Toggle { activate: false })
        );
    }

    #[test]
    fn keyboard_and_context_keep_their_own_actions() {
        let mut click = TrayClick::new();
        click.on_message(WM_LBUTTONDBLCLK);
        assert_eq!(
            click.on_message(NIN_KEYSELECT),
            Some(ClickAction::Toggle { activate: true })
        );
        assert_eq!(
            click.on_message(WM_CONTEXTMENU),
            Some(ClickAction::ContextMenu)
        );
        assert_eq!(click.on_message(WM_LBUTTONUP), None);
        click.on_message(WM_LBUTTONDBLCLK);
        click.on_message(WM_LBUTTONDOWN);
        assert_eq!(
            click.on_message(WM_LBUTTONUP),
            Some(ClickAction::Toggle { activate: false })
        );
    }

    #[test]
    fn parses_shortcuts_and_rejects_invalid_strings() {
        assert_eq!(Shortcut::parse("").unwrap(), None);
        assert!(Shortcut::parse("Ctrl+Alt+1").unwrap().is_some());
        assert!(Shortcut::parse("Ctrl+Shift+F9").unwrap().is_some());
        assert!(Shortcut::parse("Win+Alt+N").unwrap().is_some());
        assert!(Shortcut::parse("A").is_err());
        assert!(Shortcut::parse("Ctrl+Ctrl+A").is_err());
        assert!(Shortcut::parse("Ctrl+F13").is_err());
    }
}
