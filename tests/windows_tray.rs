//! End-to-end lifecycle test for the persistent tray and its WinUI child process.
//! Modeled after Sonago's windows_tray integration test.

#![cfg(windows)]

use std::{
    path::{Path, PathBuf},
    process::{Child, Command},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use windows_sys::{
    Win32::{
        Foundation::{CloseHandle, HWND, INVALID_HANDLE_VALUE},
        System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        UI::WindowsAndMessaging::{
            FindWindowExW, FindWindowW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
            PostMessageW, SW_MINIMIZE, ShowWindowAsync, WM_APP, WM_CLOSE, WM_CONTEXTMENU,
            WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP,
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

fn frontend_processes(tray_pid: u32) -> Vec<u32> {
    let mut processes = Vec::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        assert_ne!(
            snapshot, INVALID_HANDLE_VALUE,
            "could not enumerate processes"
        );
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found = Process32FirstW(snapshot, &mut entry);
        while found != 0 {
            if entry.th32ParentProcessID == tray_pid {
                processes.push(entry.th32ProcessID);
            }
            found = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
    }
    processes
}

fn visible_window(tray_pid: u32, title: *const u16) -> Option<(HWND, u32)> {
    let frontends = frontend_processes(tray_pid);
    if frontends.is_empty() {
        return None;
    }
    let mut hwnd = std::ptr::null_mut();
    loop {
        hwnd = unsafe { FindWindowExW(std::ptr::null_mut(), hwnd, std::ptr::null(), title) };
        if hwnd.is_null() {
            return None;
        }
        let mut owner_pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, &mut owner_pid) };
        if unsafe { IsWindowVisible(hwnd) } != 0 && frontends.contains(&owner_pid) {
            return Some((hwnd, owner_pid));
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

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temp_appdata =
        std::env::temp_dir().join(format!("xm6-tray-test-{}-{stamp}", std::process::id()));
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
    let menu_title = w!("Headphone Control menu");
    assert!(frontend_processes(pid).is_empty());
    assert!(visible_window(pid, main_title).is_none());
    assert!(visible_window(pid, flyout_title).is_none());

    post_tray_click(hwnd, WM_LBUTTONDOWN);
    post_tray_click(hwnd, WM_LBUTTONUP);
    let (_, flyout_pid) = wait_for(Duration::from_secs(8), || visible_window(pid, flyout_title))
        .expect("the single-click notification did not open Quick Settings");
    assert!(visible_window(pid, main_title).is_none());

    for message in [WM_LBUTTONDOWN, WM_LBUTTONUP, WM_LBUTTONDBLCLK, WM_LBUTTONUP] {
        post_tray_click(hwnd, message);
    }
    let (main, frontend_pid) = wait_for(Duration::from_secs(8), || {
        visible_window(pid, main_title).filter(|_| visible_window(pid, flyout_title).is_none())
    })
    .expect(
        "the double-click notification did not open the main window and dismiss Quick Settings",
    );
    assert_eq!(frontend_pid, flyout_pid);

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

    unsafe { PostMessageW(main, WM_CLOSE, 0, 0) };
    wait_for(Duration::from_secs(5), || {
        visible_window(pid, main_title).is_none().then_some(())
    })
    .expect("the main window did not hide to tray");

    post_tray_click(hwnd, WM_CONTEXTMENU);
    let (menu, menu_pid) = wait_for(Duration::from_secs(8), || visible_window(pid, menu_title))
        .expect("the context menu did not open");
    assert_eq!(
        menu_pid, frontend_pid,
        "the frontend retired during the grace period"
    );
    unsafe { PostMessageW(menu, WM_CLOSE, 0, 0) };
    wait_for(Duration::from_secs(8), || {
        frontend_processes(pid).is_empty().then_some(())
    })
    .expect("the idle WinUI frontend did not exit");
    assert_eq!(find_tray_window(pid), Some(hwnd));
    assert!(primary.0.try_wait().unwrap().is_none());

    // A duplicate launch must wake the tray and open a fresh frontend.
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
    let (_, reopened_pid) = wait_for(Duration::from_secs(8), || visible_window(pid, main_title))
        .expect("duplicate launch did not reopen the main window after retirement");
    assert_ne!(reopened_pid, frontend_pid);

    // Closing the tray window must cleanly stop the worker thread and exit with code 0.
    unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
    let status = wait_for(Duration::from_secs(5), || {
        primary.0.try_wait().ok().flatten()
    })
    .expect("primary instance did not exit cleanly after WM_CLOSE");
    assert!(status.success(), "primary exited with {status}");
    assert!(
        frontend_processes(pid).is_empty(),
        "frontend outlived its tray"
    );

    // With close-to-tray disabled, closing the foreground window stops both processes.
    std::fs::write(
        settings_dir.join("settings.json"),
        r#"{"close_to_tray":false,"minimize_to_tray":false,"startup":false,"shortcuts":["","",""],"low_battery":[20,10,5],"notification_sound":false,"full_charge":false,"theme":"system"}"#,
    )
    .unwrap();
    let mut foreground = AppProcess(
        Command::new(&executable)
            .env("LOCALAPPDATA", &temp_appdata)
            .spawn()
            .expect("launch foreground instance"),
    );
    let foreground_pid = foreground.0.id();
    let (main, _) = wait_for(Duration::from_secs(8), || {
        visible_window(foreground_pid, main_title)
    })
    .expect("foreground launch did not open the main window");
    unsafe { PostMessageW(main, WM_CLOSE, 0, 0) };
    let status = wait_for(Duration::from_secs(8), || {
        foreground.0.try_wait().ok().flatten()
    })
    .expect("closing the main window did not stop the tray");
    assert!(status.success(), "foreground instance exited with {status}");
    assert!(frontend_processes(foreground_pid).is_empty());

    // Abruptly terminating the tray must still terminate its active frontend via the Job Object.
    let mut killed_tray = AppProcess(
        Command::new(&executable)
            .env("LOCALAPPDATA", &temp_appdata)
            .spawn()
            .expect("launch tray for abrupt termination test"),
    );
    let killed_pid = killed_tray.0.id();
    let (_, active_frontend_pid) = wait_for(Duration::from_secs(8), || {
        visible_window(killed_pid, main_title)
    })
    .expect("tray did not open main window before abrupt termination");
    killed_tray.0.kill().expect("kill tray process");
    let _ = killed_tray.0.wait();
    wait_for(Duration::from_secs(4), || {
        (!frontend_processes(killed_pid).contains(&active_frontend_pid)).then_some(())
    })
    .expect("frontend process survived abrupt tray termination (Job Object cleanup failed)");

    let crash_log = settings_dir.join("last-error.log");
    assert!(
        !crash_log.exists(),
        "unexpected crash log written: {}",
        std::fs::read_to_string(&crash_log).unwrap_or_default()
    );

    let _ = std::fs::remove_dir_all(&temp_appdata);
}
