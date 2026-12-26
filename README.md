# Headphone Control

A native Windows utility for Sony WH-1000XM6 headphones. It uses Rust, GPUI Kit, and Windows Bluetooth Classic RFCOMM. Settings travel directly between the PC and the headphones.

## Run

Pair and connect the headphones in **Windows Settings → Bluetooth & devices**. Start Headphone Control. It opens the control connection automatically when Windows reports one connected XM6. For other cases, select **Connect** beside the paired headset.

The app uses the Sony **Serial HPC** service. **Disconnect** in the header closes that control connection. Audio and pairing are managed by Windows. The app requires no account, administrator privileges, driver installation, or Internet connection.

## Controls

- **Listening** offers noise cancelling, Ambient Sound, off, ambient level, Focus on Voice, and automatic ambient sensitivity. Sound and playback settings appear when the headset reports them.
- **Equalizer** shows the headset’s preset and ten bands from 31 Hz to 16 kHz. Preset changes apply immediately. **Apply custom** sends the edited curve to the headset.
- **Devices** shows the audio source and the devices paired with the headset. Use Multipoint to connect or disconnect a paired device or choose another connected audio source. Available device settings include wear detection, head gestures, touch controls, call sidetone, voice guidance volume, noise button modes, automatic power off, and power off.
- **Battery** is read from Sony’s protocol and refreshed while connected. The header shows the latest headset reading.

Supported settings vary by firmware and the current listening mode. A phone or another controller can occupy the Sony control channel. If the connection fails, close the other controller and retry.

## Build and test

Use the Rust MSVC toolchain and Visual Studio Build Tools with **Desktop development with C++** and a Windows SDK. The repository pins the Rust toolchain used for the build.

```powershell
cargo build --release --locked
cargo test --locked
```

The portable executable is `target/release/headphone-control.exe`. To test the actual Bluetooth handshake and read the reported features, connect a powered XM6 and close any other controller.

```powershell
cargo test live_headset -- --ignored --nocapture
```

Set `XM6_LIVE_WRITE=1` for that test to verify real noise control, EQ preset, custom EQ, and DSEE writes. The test restores the original values and leaves audio source selection and device power alone.

## Implementation and upstream research

- **Nullpoint** supplied the firmware 3.1.5 wire reference and frame, EQ, ambient, and Multipoint test cases. The Rust port adopts its device-driven acknowledgements, capability checks, and readback after writes. [Protocol](https://github.com/mehrshaad/nullpoint/blob/a8411be30560cc86e215e39c89494c668d26fab2/PROTOCOL.md) · [Tests](https://github.com/mehrshaad/nullpoint/tree/a8411be30560cc86e215e39c89494c668d26fab2/packages/core/test)
- **ibatra/sony-headphones-client** confirmed the desktop Winsock approach. The Windows transport in this project uses the Windows SDK bindings and resolves Sony’s Serial HPC service through SDP. [Windows backend](https://github.com/ibatra/sony-headphones-client/blob/f870a820b42423d1c89978c6a7b0c90d1d991d17/src-tauri/src/bluetooth/windows.rs) · [Microsoft Bluetooth connect documentation](https://learn.microsoft.com/en-us/windows/win32/bluetooth/bluetooth-and-connect)
- **mos9527/SonyHeadphonesClient** supplied the generated MDR V2 layouts, the XM6 support matrix, the Windows connection reference, and the reference for capabilities beyond the core noise and EQ controls. [XM6 matrix](https://github.com/mos9527/SonyHeadphonesClient/blob/5e02de265e1256f0ae4fe5788495de4c1460a9e2/docs/device-support/WH-1000XM6.md) · [libmdr](https://github.com/mos9527/SonyHeadphonesClient/tree/5e02de265e1256f0ae4fe5788495de4c1460a9e2/libmdr) · [Replay tests](https://github.com/mos9527/SonyHeadphonesClient/tree/5e02de265e1256f0ae4fe5788495de4c1460a9e2/tests)
- **Zed** informed the compact desktop layout and provides the GPUI backend. **GPUI Kit** supplies the window root, theme, icons, tabs, buttons, sliders, menus, switches, dialogs, and scrollbars. The main thread owns the view, and one worker owns the control socket. [Zed](https://github.com/zed-industries/zed/tree/653d9b9fb1201edc55902db5996e190e260f720c) · [GPUI Kit](https://github.com/longbridge/gpui-component/tree/5d8378517f24b3f36c8e9d814369202a2812c6bb)

Licensed under Apache-2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE) for upstream attributions. This project is independent of Sony.
