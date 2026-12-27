<div align="center">
  <img src="assets/logo.png" alt="Headphone Control logo" width="120" height="120" />
  <h1>Headphone Control</h1>
  <p>A native Windows 11 companion app for <strong>Sony WH-1000XM6</strong> headphones.</p>
  <p>
    <a href="https://github.com/wonszux/sony-headphone-control/releases/latest">
      <img src="https://img.shields.io/github/v/release/wonszux/sony-headphone-control?style=flat-square&logo=github" alt="Latest Release" />
    </a>
    <a href="https://github.com/wonszux/sony-headphone-control/actions/workflows/windows.yml">
      <img src="https://img.shields.io/github/actions/workflow/status/wonszux/sony-headphone-control/windows.yml?style=flat-square&label=Windows%20CI" alt="Windows CI" />
    </a>
    <img src="https://img.shields.io/badge/Windows%2011-x64%20%7C%20ARM64-0078D4?style=flat-square&logo=windows11&logoColor=white" alt="Windows 11 x64 | ARM64" />
    <a href="LICENSE">
      <img src="https://img.shields.io/badge/License-Apache--2.0-blue?style=flat-square" alt="Apache-2.0 License" />
    </a>
  </p>
</div>

The **Rust native core (`xm6_core.dll`)** keeps Bluetooth, Sony MDR V2 state, reconnection, and the tray icon running in a lightweight tray process. The **C# / .NET 10 / WinUI 3** interface opens on demand in a separate process and exits after 2 seconds with all its windows hidden.

## Screenshots

<table>
  <tr>
    <td align="center" width="68%">
      <img src="assets/screenshots/overview.png" alt="Headphone Control — Overview" />
      <br /><sub><strong>Overview</strong> — ANC / Ambient Sound, Speak-to-Chat, DSEE Extreme &amp; playback controls</sub>
    </td>
    <td align="center" width="32%">
      <img src="assets/screenshots/flyout.png" alt="Headphone Control — Quick Settings tray flyout" />
      <br /><sub><strong>Quick Settings Flyout</strong> — Acrylic taskbar popup</sub>
    </td>
  </tr>
</table>

<table>
  <tr>
    <td align="center" width="50%">
      <img src="assets/screenshots/sound.png" alt="Headphone Control — Sound & 10-band Equalizer" />
      <br /><sub><strong>Sound</strong> — 10-band Equalizer (31 Hz–16 kHz, ±6 dB) &amp; listening effects</sub>
    </td>
    <td align="center" width="50%">
      <img src="assets/screenshots/settings.png" alt="Headphone Control — Settings" />
      <br /><sub><strong>Settings</strong> — Tray behavior, theme, global hotkeys &amp; battery alerts</sub>
    </td>
  </tr>
</table>

## Download

Grab the latest per-user installer (`*-setup.exe`) or portable archive (`*.zip`) for **Windows 11 x64 / ARM64** from the [**Releases**](https://github.com/wonszux/sony-headphone-control/releases/latest) page. No separate .NET or Windows App Runtime installation is required.

## Features

- **Battery & charging status** read directly over Sony MDR V2, displayed in both the app and a **dynamic DPI- and taskbar-theme-aware system tray icon** with live percentage readout.
- **Quick Settings-style tray flyout** anchored to the taskbar with native rounded Desktop Acrylic, smooth slide-in/slide-out animations, ANC / Ambient Sound / Off segmented control, ambient level slider, Speak-to-Chat, and Focus on Voice.
- **Full WinUI 3 main app** with Mica backdrop and Windows 11 Settings controls:
  - **Overview:** Noise cancelling, Ambient Sound, level slider, Focus on Voice, Auto ambient level & sensitivity, Speak-to-Chat, DSEE Extreme, playback controls, and headset volume.
  - **Sound:** 10-band Equalizer (31 Hz–16 kHz, ±6 dB) with preset switching and custom curve editing, plus listening effects (Speak-to-Chat detection/resume, Spatial/Cinema upmix, Background music & room size).
  - **Devices:** Multipoint device list (switch audio source, connect/disconnect devices, refresh) and headphone settings (Multipoint toggle, touch sensor, call sidetone, pause on removal, head gestures, automatic power off, noise button cycle, voice guidance volume, codec readout, power off).
  - **Settings:** Close/minimize to tray, Start with Windows (`--background`), Light/Dark/System theme, customizable global keyboard shortcuts, and configurable low-battery / full-charge Windows Action Center notifications.
- **Automatic reconnection** with bounded exponential backoff, Bluetooth radio/ACL event notifications (`WM_DEVICECHANGE`), and power-resume recovery (`PBT_APMRESUMEAUTOMATIC`).
- **Single-instance behavior** with an on-demand interface tied to a Windows Job Object (`KILL_ON_JOB_CLOSE`) for guaranteed cleanup. Works fully locally with no account required.

## Architecture

```mermaid
flowchart LR
    subgraph Process["Persistent tray process"]
        direction TB
        Host["TrayHost.cs + ChildProcessJob.cs<br/>Win32 loop & Job Object"]
        subgraph Core["Rust Core (xm6_core.dll)"]
            direction TB
            Session["session.rs<br/>RFCOMM worker, reconnect"]
            Protocol["frame.rs / protocol.rs<br/>Sony MDR V2 codec"]
            Bluetooth["bluetooth.rs<br/>Bluetooth Classic RFCOMM"]
            Tray["tray/<br/>Dynamic DPI icon, geometry"]
            Prefs["preferences.rs<br/>Settings, battery alerts"]
            Session --> Protocol --> Bluetooth
            Session --> Tray
            Session --> Prefs
        end

        Host <-->|"C ABI (P/Invoke)"| Core
    end

    subgraph UI["On-demand C# / .NET 10 / WinUI 3 process"]
        direction TB
        State["HeadphoneState<br/>x:Bind view model"]
        Flyout["FlyoutWindow / TrayMenuWindow<br/>Rounded Desktop Acrylic"]
        Main["MainWindow<br/>Mica + Settings pages"]
        State --> Flyout
        State --> Main
    end

    Host <-->|"Private pipes inherited at launch"| State
    Headset(["Sony WH-1000XM6<br/>Bluetooth Classic"])
    Bluetooth <-->|"MDR V2 over RFCOMM"| Headset
```

- **Rust (`src/`)** is the single source of truth for headphone state, preferences (`%LOCALAPPDATA%\Headphone Control\settings.json`), and native Action Center battery notifications (`Shell_NotifyIconW`).
- **On-demand WinUI** — `--background` starts the tray without opening a window (~11–22 MB working set). An open request launches the frontend inside a `KILL_ON_JOB_CLOSE` Windows Job Object or reuses it during the 2-second grace period. When the frontend retires, WinUI/XAML memory is reclaimed while the tray icon, Bluetooth connection, hotkeys, and notifications remain active.
- **Event-driven state** — the RFCOMM worker wakes the tray thread. The tray forwards raw JSON snapshots and actions to the frontend over redirected standard streams with zero polling timers.

## Build & Run

### Prerequisites

- Windows 11 (x64 or ARM64)
- Rust toolchain (pinned in `rust-toolchain.toml`) with MSVC Build Tools & Windows SDK
- .NET 10 SDK (pinned in `global.json`)

### Local development

```powershell
# Build (compiles xm6_core.dll automatically via MSBuild) and launch
.\dev.ps1

# Build Release without launching
.\dev.ps1 -Configuration Release -NoRun

# Launch directly into the system tray
.\dev.ps1 -Background
```

### Tests

```powershell
# Rust core unit tests (framing, protocol, preferences, placement, tray icon, bridge, queue)
cargo test --locked

# C# regression tests (IPC pipes, JSON contract, view-model state, Job Object lifecycle)
dotnet test tests/HeadphoneControl.Tests/HeadphoneControl.Tests.csproj

# End-to-end tray startup, single-instance handoff, and clean shutdown test (requires Release build)
cargo test --locked --test windows_tray -- --ignored --nocapture

# Live WH-1000XM6 handshake, state sync, and reconnect test (requires paired & powered XM6)
cargo test live_headset -- --ignored --nocapture

# Optional live read/write verification (restores original settings)
$env:XM6_LIVE_WRITE = "1"
cargo test live_headset -- --ignored --nocapture
```

## Distribution

The app ships unpackaged (`WindowsPackageType=None`) with **self-contained .NET 10 + modular Windows App SDK (`WinUI` + `DWrite`)** — requiring no separate .NET or Windows App Runtime installation. Both portable ZIP archives and per-user Inno Setup installers (`installer/headphone-control.iss`) are produced by `.github/workflows/release.yml`.

## Upstream Research & Attribution

- **Nullpoint** — MDR V2 firmware 3.1.5 wire reference and test cases.
- **mos9527/SonyHeadphonesClient** & **Plutoberth/SonyHeadphonesClient** — MDR V2 structures and XM6 capability matrix.
- **Sonago** (MIT) — native Rust DLL + WinUI 3 bridge, taskbar placement, rounded Acrylic compositor (`CompactBackdrop`), and tray context menu architecture.
- **WinUIEx** (MIT) & **Windows Community Toolkit** (MIT) — WinUI 3 backdrop hosting, `SettingsCard`, `SettingsExpander`, and `Segmented` controls.

Licensed under Apache-2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE). This project is independent of Sony.
