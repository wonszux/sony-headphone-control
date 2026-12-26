# Headphone Control

A native Windows 11 companion app for **Sony WH-1000XM6** headphones.

Built with a single-process hybrid architecture: a **Rust native core (`xm6_core.dll`)** owning Bluetooth Classic RFCOMM, Sony MDR V2 protocol state, reconnection, tray icon rendering, and Win32 shell geometry, paired with a **C# / .NET 10 / WinUI 3** frontend styled with Fluent Design, Mica, and Acrylic.

## Features

- **Battery & charging status** read directly over Sony MDR V2, displayed in both the app and a **dynamic DPI- and taskbar-theme-aware system tray icon** with live percentage readout.
- **Quick Settings-style tray flyout** anchored to the taskbar with native rounded Desktop Acrylic, smooth slide-in/slide-out animations, ANC / Ambient Sound / Off segmented control, ambient level slider, Speak-to-Chat, and Focus on Voice.
- **Full WinUI 3 main app** with Mica backdrop and Windows 11 Settings controls:
  - **Overview:** Noise cancelling, Ambient Sound, level slider, Focus on Voice, Auto ambient level & sensitivity, Speak-to-Chat, DSEE Extreme, playback controls, and headset volume.
  - **Sound:** 10-band Equalizer (31 Hz–16 kHz, ±6 dB) with preset switching and custom curve editing, plus listening effects (Speak-to-Chat detection/resume, Spatial/Cinema upmix, Background music & room size).
  - **Devices:** Multipoint device list (switch audio source, connect/disconnect devices, refresh) and headphone settings (Multipoint toggle, touch sensor, call sidetone, pause on removal, head gestures, automatic power off, noise button cycle, voice guidance volume, codec readout, power off).
  - **Settings:** Close/minimize to tray, Start with Windows (`--background`), Light/Dark/System theme, customizable global keyboard shortcuts, and configurable low-battery / full-charge Windows Action Center notifications.
- **Automatic reconnection** with bounded exponential backoff and power-resume recovery (`PBT_APMRESUMEAUTOMATIC`).
- **Single-instance behavior**, zero background daemons, no IPC, no account or cloud connection required.

## Architecture

```text
┌────────────────────────────────────────────────────────────────┐
│                  Single Windows Process                        │
│                                                                │
│  ┌──────────────────────────────┐  P/Invoke (5-fn C ABI)       │
│  │  C# / .NET 10 / WinUI 3      │ ◄──────────────────────────► │
│  │  - Program.cs (headless tray)│  xm6_start / xm6_set_wake    │
│  │  - HeadphoneState (x:Bind)   │  xm6_invoke / xm6_free       │
│  │  - FlyoutWindow (Acrylic)    │  xm6_stop + Wake callback    │
│  │  - TrayMenuWindow (Acrylic)  │                              │
│  │  - MainWindow (Mica)         │  ┌─────────────────────────┐ │
│  └──────────────────────────────┘  │  Rust Core (xm6_core)   │ │
│                                    │  - bluetooth.rs (RFCOMM)│ │
│                                    │  - frame.rs / protocol  │ │
│                                    │  - session.rs (worker)  │ │
│                                    │  - tray/ (icon, layout) │ │
│                                    │  - preferences.rs       │ │
│                                    └─────────────────────────┘ │
└────────────────────────────────────────────────────────────────┘
```

- **Rust (`src/`)** is the single source of truth for headphone state, preferences (`%LOCALAPPDATA%\Headphone Control\settings.json`), and native Action Center battery notifications (`Shell_NotifyIconW`).
- **Deferred WinUI initialization** — launching with `--background` runs a pure Win32 tray message loop with zero WinUI/XAML/GPU DLLs loaded until the user opens a window.
- **Zero UI polling timers** — the RFCOMM worker pushes events over an internal queue and wakes the host dispatcher; background updates do not touch UI state while all windows are hidden.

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
- **Sonago** (MIT) — single-process Rust DLL + WinUI 3 bridge, taskbar placement, rounded Acrylic compositor (`CompactBackdrop`), and tray context menu architecture.
- **WinUIEx** (MIT) & **Windows Community Toolkit** (MIT) — WinUI 3 backdrop hosting, `SettingsCard`, `SettingsExpander`, and `Segmented` controls.

Licensed under Apache-2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE). This project is independent of Sony.
