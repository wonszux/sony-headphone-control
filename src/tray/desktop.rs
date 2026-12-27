//! Desktop geometry, multi-monitor taskbar placement, single-instance mutex, and autostart.
//! Taskbar edge & placement geometry adapted from Sonago (MIT License). See NOTICE.

use std::{ffi::OsStr, io, mem::size_of, os::windows::ffi::OsStrExt, path::Path, ptr};

use serde::Serialize;
use windows_sys::{
    Win32::{
        Foundation::{
            CloseHandle, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, GetLastError, HANDLE, HWND,
            POINT, RECT,
        },
        Graphics::Gdi::{
            GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
            MonitorFromRect,
        },
        Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW},
        System::{
            Registry::{
                HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW,
                RegOpenKeyExW, RegSetValueExW,
            },
            Threading::CreateMutexW,
        },
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Shell::{
                ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_GETAUTOHIDEBAREX, ABM_GETTASKBARPOS,
                APPBARDATA, SHAppBarMessage,
            },
            WindowsAndMessaging::{
                AllowSetForegroundWindow, FindWindowExW, FindWindowW, GetClassNameW, GetWindowRect,
                GetWindowThreadProcessId, PostMessageW,
            },
        },
    },
    core::w,
};

use crate::Result;

const STARTUP_NAME: *const u16 = w!("Headphone Control");

pub(crate) struct InstanceGuard(HANDLE);

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

pub(crate) fn single_instance(
    window_class: *const u16,
    open_message: u32,
) -> io::Result<Option<InstanceGuard>> {
    unsafe {
        let mutex = CreateMutexW(ptr::null(), 0, w!("Local\\HeadphoneControl-rfcomm"));
        let last_error = GetLastError();
        if mutex.is_null() {
            return Err(io::Error::from_raw_os_error(last_error as i32));
        }
        let guard = InstanceGuard(mutex);
        if last_error == ERROR_ALREADY_EXISTS {
            let hwnd = FindWindowW(window_class, ptr::null());
            if !hwnd.is_null() {
                let mut pid = 0;
                GetWindowThreadProcessId(hwnd, &mut pid);
                if pid != 0 {
                    AllowSetForegroundWindow(pid);
                }
                PostMessageW(hwnd, open_message, 0, 0);
            }
            return Ok(None);
        }
        Ok(Some(guard))
    }
}

pub(crate) fn anchor(rect: Option<RECT>) -> RECT {
    rect.filter(|rect| rect.right > rect.left && rect.bottom > rect.top)
        .unwrap_or_else(|| {
            let POINT { x, y } = super::cursor();
            RECT {
                left: x,
                top: y,
                right: x + 1,
                bottom: y + 1,
            }
        })
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Placement {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    dpi: u32,
    edge: TaskbarEdge,
    work_area: WorkArea,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct WorkArea {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum TaskbarEdge {
    Left,
    Top,
    Right,
    Bottom,
}

impl TaskbarEdge {
    fn from_rect(screen: RECT, bar: RECT) -> Self {
        if bar.right - bar.left >= bar.bottom - bar.top {
            if bar.top + bar.bottom < screen.top + screen.bottom {
                Self::Top
            } else {
                Self::Bottom
            }
        } else if bar.left + bar.right < screen.left + screen.right {
            Self::Left
        } else {
            Self::Right
        }
    }

    fn from_work_area(screen: RECT, work: RECT) -> Self {
        [
            (screen.bottom - work.bottom, Self::Bottom),
            (work.top - screen.top, Self::Top),
            (work.left - screen.left, Self::Left),
            (screen.right - work.right, Self::Right),
        ]
        .into_iter()
        .max_by_key(|&(inset, _)| inset)
        .filter(|&(inset, _)| inset > 0)
        .map_or(Self::Bottom, |(_, edge)| edge)
    }

    fn reserve(self, screen: RECT, work: RECT, bar: RECT) -> RECT {
        // Autohiding bars can sit outside rcMonitor. Keep their fully revealed
        // thickness clear so a slide ends at the same edge while the bar moves.
        let width = bar.right - bar.left;
        let height = bar.bottom - bar.top;
        let mut work = work;
        match self {
            Self::Left => work.left = work.left.max(screen.left + width).min(work.right - 1),
            Self::Top => work.top = work.top.max(screen.top + height).min(work.bottom - 1),
            Self::Right => work.right = work.right.min(screen.right - width).max(work.left + 1),
            Self::Bottom => work.bottom = work.bottom.min(screen.bottom - height).max(work.top + 1),
        }
        work
    }
}

fn taskbar(monitor: HMONITOR, screen: RECT) -> Option<(TaskbarEdge, RECT)> {
    let mut data = APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        ..Default::default()
    };
    if unsafe { SHAppBarMessage(ABM_GETTASKBARPOS, &mut data) } != 0
        && unsafe { MonitorFromRect(&data.rc, MONITOR_DEFAULTTONEAREST) } == monitor
    {
        return Some((TaskbarEdge::from_rect(screen, data.rc), data.rc));
    }

    for (native, edge) in [
        (ABE_LEFT, TaskbarEdge::Left),
        (ABE_TOP, TaskbarEdge::Top),
        (ABE_RIGHT, TaskbarEdge::Right),
        (ABE_BOTTOM, TaskbarEdge::Bottom),
    ] {
        data.uEdge = native;
        data.rc = screen;
        let hwnd = unsafe { SHAppBarMessage(ABM_GETAUTOHIDEBAREX, &mut data) } as HWND;
        if hwnd.is_null() {
            continue;
        }
        let mut class = [0u16; 64];
        let len =
            unsafe { GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32) }.max(0) as usize;
        if matches!(
            String::from_utf16_lossy(&class[..len]).as_str(),
            "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        ) && let Some(rect) = window_rect(hwnd)
        {
            return Some((edge, rect));
        }
    }

    let mut hwnd = unsafe { FindWindowW(w!("Shell_TrayWnd"), ptr::null()) };
    if !hwnd.is_null()
        && let Some(rect) = window_rect(hwnd)
        && unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST) } == monitor
    {
        return Some((TaskbarEdge::from_rect(screen, rect), rect));
    }

    hwnd = ptr::null_mut();
    loop {
        hwnd = unsafe {
            FindWindowExW(
                ptr::null_mut(),
                hwnd,
                w!("Shell_SecondaryTrayWnd"),
                ptr::null(),
            )
        };
        if hwnd.is_null() {
            return None;
        }
        if let Some(rect) = window_rect(hwnd)
            && unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST) } == monitor
        {
            return Some((TaskbarEdge::from_rect(screen, rect), rect));
        }
    }
}

fn window_rect(hwnd: HWND) -> Option<RECT> {
    let mut rect = RECT::default();
    (unsafe { GetWindowRect(hwnd, &mut rect) } != 0).then_some(rect)
}

pub(crate) enum PlacementTarget {
    Panel,
    TrayMenu,
}

pub(crate) fn placement(
    rect: RECT,
    logical_width: i32,
    logical_height: i32,
    target: PlacementTarget,
) -> Result<Placement> {
    let center = POINT {
        x: (rect.left + rect.right) / 2,
        y: (rect.top + rect.bottom) / 2,
    };
    let monitor = unsafe { MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
        return Err(io::Error::last_os_error().into());
    }
    let (mut dpi_x, mut dpi_y) = (96, 96);
    let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    let (work, edge) = if let Some((edge, bar)) = taskbar(monitor, info.rcMonitor) {
        (edge.reserve(info.rcMonitor, info.rcWork, bar), edge)
    } else {
        (
            info.rcWork,
            TaskbarEdge::from_work_area(info.rcMonitor, info.rcWork),
        )
    };
    Ok(place(
        work,
        logical_width,
        logical_height,
        dpi_x.max(96),
        target,
        rect,
        edge,
    ))
}

fn place(
    work: RECT,
    logical_width: i32,
    logical_height: i32,
    dpi: u32,
    target: PlacementTarget,
    anchor: RECT,
    edge: TaskbarEdge,
) -> Placement {
    let scale = |value: i32| (value * dpi as i32 + 48) / 96;
    let margin = scale(if matches!(target, PlacementTarget::TrayMenu) {
        6
    } else {
        12
    });
    let (mut left, mut top, mut right, mut bottom) = (
        work.left + margin,
        work.top + margin,
        work.right - margin,
        work.bottom - margin,
    );
    if matches!(target, PlacementTarget::TrayMenu) {
        let slide = scale(12);
        match edge {
            TaskbarEdge::Left => left += slide,
            TaskbarEdge::Top => top += slide,
            TaskbarEdge::Right => right -= slide,
            TaskbarEdge::Bottom => bottom -= slide,
        }
    }
    let max_width = (right - left).max(1);
    let max_height = (bottom - top).max(1);
    let width = scale(logical_width.clamp(1, 4096)).clamp(1, max_width);
    let height = scale(logical_height.clamp(1, 4096)).clamp(1, max_height);
    let (x, y) = match target {
        PlacementTarget::Panel => (
            if edge == TaskbarEdge::Left {
                left
            } else {
                right - width
            },
            if edge == TaskbarEdge::Top {
                top
            } else {
                bottom - height
            },
        ),
        PlacementTarget::TrayMenu => {
            let gap = scale(16);
            let (x, y) = match edge {
                TaskbarEdge::Left => (anchor.right + gap, anchor.bottom - height),
                TaskbarEdge::Top => (anchor.right - width, anchor.bottom + gap),
                TaskbarEdge::Right => (anchor.left - gap - width, anchor.bottom - height),
                TaskbarEdge::Bottom => (anchor.right - width, anchor.top - gap - height),
            };
            (
                x.clamp(left, (right - width).max(left)),
                y.clamp(top, (bottom - height).max(top)),
            )
        }
    };
    Placement {
        x,
        y,
        width,
        height,
        dpi,
        edge,
        work_area: WorkArea {
            left: work.left,
            top: work.top,
            right: work.right,
            bottom: work.bottom,
        },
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_panel_twelve_pixels_inside_bottom_right() {
        let work = RECT {
            left: 0,
            right: 1920,
            top: 0,
            bottom: 1032,
        };
        let compact = place(
            work,
            368,
            240,
            96,
            PlacementTarget::Panel,
            work,
            TaskbarEdge::Bottom,
        );
        assert_eq!((compact.x, compact.y), (1540, 780));
    }

    #[test]
    fn scales_panel_margin_on_negative_coordinate_monitors() {
        let work = RECT {
            left: -1920,
            right: -50,
            top: -120,
            bottom: 960,
        };
        let compact = place(
            work,
            368,
            240,
            144,
            PlacementTarget::Panel,
            work,
            TaskbarEdge::Bottom,
        );
        assert_eq!((compact.x, compact.y), (-620, 582));
    }

    #[test]
    fn places_tray_menu_above_overflow_icon_on_scaled_monitor() {
        let work = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1032,
        };
        let icon = RECT {
            left: -240,
            top: 970,
            right: -200,
            bottom: 1010,
        };
        let menu = place(
            work,
            190,
            110,
            144,
            PlacementTarget::TrayMenu,
            icon,
            TaskbarEdge::Bottom,
        );
        assert_eq!(
            (menu.x, menu.y, menu.width, menu.height),
            (-485, 781, 285, 165)
        );
    }

    #[test]
    fn hidden_taskbars_keep_the_same_docking_boundary_as_revealed_taskbars() {
        let screen = RECT {
            left: -1920,
            top: -1080,
            right: 0,
            bottom: 0,
        };
        for (edge, revealed, hidden) in [
            (
                TaskbarEdge::Left,
                RECT {
                    right: -1872,
                    ..screen
                },
                RECT {
                    left: -1966,
                    right: -1918,
                    ..screen
                },
            ),
            (
                TaskbarEdge::Bottom,
                RECT { top: -48, ..screen },
                RECT {
                    top: -2,
                    bottom: 46,
                    ..screen
                },
            ),
        ] {
            assert_eq!(TaskbarEdge::from_rect(screen, revealed), edge);
            assert_eq!(TaskbarEdge::from_rect(screen, hidden), edge);
            let tuple = |r: RECT| (r.left, r.top, r.right, r.bottom);
            assert_eq!(
                tuple(edge.reserve(screen, screen, revealed)),
                tuple(edge.reserve(screen, screen, hidden))
            );
        }
    }
}
