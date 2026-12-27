//! End-to-end Windows lifecycle test for the built WinUI 3 + Rust core binary.
//! Modeled after Sonago's windows_tray integration test.

#![cfg(windows)]

use std::{
    path::{Path, PathBuf},
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};

use windows_sys::{
    Win32::{
        Foundation::HWND,
        UI::WindowsAndMessaging::{
            FindWindowExW, FindWindowW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
            PostMessageW, SW_MINIMIZE, ShowWindowAsync, WM_APP, WM_CLOSE, WM_LBUTTONDBLCLK,
            WM_LBUTTONDOWN, WM_LBUTTONUP,
        },
    },
    core::w,
};

struct AppProcess(Child);

impl Drop for AppProcess {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

fn wait_for<T>(timeout: Duration, mut check: impl FnMut() -> Option<T>) -> Option<T> {
    let start = Instant::now();
    loop {
        if let Some(value) = check() {
            return Some(value);
        }
        if start.elapsed() >= timeout {
            return None;
        }
        thread::sleep(Duration::from_millis(40));
    }
}

fn find_tray_window(pid: u32) -> Option<HWND> {
    let hwnd = unsafe {
        FindWindowW(
            w!("Headphone Control Notification Window"),
            w!("Headphone Control"),
        )
    };
    if hwnd.is_null() {
        return None;
    }
    let mut owner_pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, &mut owner_pid) };
    (owner_pid == pid).then_some(hwnd)
}

fn visible_window(pid: u32, title: *const u16) -> Option<HWND> {
    let mut hwnd = std::ptr::null_mut();
    loop {
        hwnd = unsafe { FindWindowExW(std::ptr::null_mut(), hwnd, std::ptr::null(), title) };
        if hwnd.is_null() {
            return None;
        }
        let mut owner_pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, &mut owner_pid) };
        if owner_pid == pid && unsafe { IsWindowVisible(hwnd) } != 0 {
            return Some(hwnd);
        }
    }
}

fn post_tray_click(hwnd: HWND, message: u32) {
    // NOTIFYICON_VERSION_4 uses the high word for the icon identifier.
    assert_ne!(
        unsafe { PostMessageW(hwnd, WM_APP + 1, 0, (1 << 16 | message) as isize) },
        0
    );
}

#[test]
#[ignore = "requires a built WinUI app (run .\\dev.ps1 -Configuration Release -NoRun or set XM6_WINUI_EXE)"]
fn background_startup_single_instance_and_clean_shutdown() {
    let executable = std::env::var_os("XM6_WINUI_EXE").map_or_else(
        || {
            let runtime = if cfg!(target_arch = "aarch64") {
                "win-arm64"
            } else {
                "win-x64"
            };
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("target/winui")
                .join(runtime)
                .join("Release/app/headphone-control.exe")
        },
        PathBuf::from,
    );
    assert!(
        executable.is_file(),
        "Build the WinUI Release app or set XM6_WINUI_EXE (missing {})",
        executable.display()
    );

    let temp_appdata = std::env::temp_dir().join(format!(
        "xm6-tray-test-{}-{}",
        std::process::id(),
        Instant::now().elapsed().as_nanos()
    ));
    let settings_dir = temp_appdata.join("Headphone Control");
    std::fs::create_dir_all(&settings_dir).unwrap();
    std::fs::write(
        settings_dir.join("settings.json"),
        r#"{"close_to_tray":true,"minimize_to_tray":false,"startup":false,"shortcuts":["","",""],"low_battery":[20,10,5],"notification_sound":false,"full_charge":false,"theme":"system"}"#,
    )
    .unwrap();

    let mut primary = AppProcess(
        Command::new(&executable)
            .arg("--background")
            .env("LOCALAPPDATA", &temp_appdata)
            .spawn()
            .expect("launch primary headless instance"),
    );

    let hwnd = wait_for(Duration::from_secs(6), || find_tray_window(primary.0.id()))
        .expect("primary instance did not create its tray notification window");
    let pid = primary.0.id();
    let main_title = w!("Headphone Control");
    let flyout_title = w!("Headphone quick controls");
    assert!(visible_window(pid, main_title).is_none());
    assert!(visible_window(pid, flyout_title).is_none());

    post_tray_click(hwnd, WM_LBUTTONDOWN);
    post_tray_click(hwnd, WM_LBUTTONUP);
    wait_for(Duration::from_secs(5), || visible_window(pid, flyout_title))
        .expect("the single-click notification did not open Quick Settings");
    assert!(visible_window(pid, main_title).is_none());

    for message in [WM_LBUTTONDOWN, WM_LBUTTONUP, WM_LBUTTONDBLCLK, WM_LBUTTONUP] {
        post_tray_click(hwnd, message);
    }
    let main = wait_for(Duration::from_secs(5), || {
        visible_window(pid, main_title).filter(|_| visible_window(pid, flyout_title).is_none())
    })
    .expect(
        "the double-click notification did not open the main window and dismiss Quick Settings",
    );

    assert_ne!(unsafe { ShowWindowAsync(main, SW_MINIMIZE) }, 0);
    wait_for(Duration::from_secs(5), || {
        (unsafe { IsIconic(main) } != 0).then_some(())
    })
    .expect("the main window did not minimize");
    for message in [WM_LBUTTONDOWN, WM_LBUTTONUP, WM_LBUTTONDBLCLK, WM_LBUTTONUP] {
        post_tray_click(hwnd, message);
    }
    wait_for(Duration::from_secs(5), || {
        (unsafe { IsIconic(main) } == 0 && visible_window(pid, flyout_title).is_none())
            .then_some(())
    })
    .expect("the double-click notification did not restore the main window");

    // A duplicate launch must signal the primary instance and exit cleanly on its own.
    let mut duplicate = AppProcess(
        Command::new(&executable)
            .arg("--background")
            .env("LOCALAPPDATA", &temp_appdata)
            .spawn()
            .expect("launch duplicate instance"),
    );
    let dup_status = wait_for(Duration::from_secs(5), || {
        duplicate.0.try_wait().ok().flatten()
    })
    .expect("duplicate instance did not exit promptly");
    assert!(dup_status.success(), "duplicate exited with {dup_status}");

    // Closing the tray window must cleanly stop the worker thread and exit with code 0.
    unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
    let status = wait_for(Duration::from_secs(5), || {
        primary.0.try_wait().ok().flatten()
    })
    .expect("primary instance did not exit cleanly after WM_CLOSE");
    assert!(status.success(), "primary exited with {status}");

    let crash_log = settings_dir.join("last-error.log");
    assert!(
        !crash_log.exists(),
        "unexpected crash log written: {}",
        std::fs::read_to_string(&crash_log).unwrap_or_default()
    );

    let _ = std::fs::remove_dir_all(&temp_appdata);
}
