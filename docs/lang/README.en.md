# Plus Keep

[日本語](../../README.md) | **English** | [简体中文](README.zh-hans.md) | [繁體中文](README.zh-hant.md) | [한국어](README.ko.md)

A Windows application that sends heart rate readings from a Bluetooth LE heart rate monitor to VRChat over OSC.  
Plus Keep displays your heart rate in real time and sends it to VRChat via OSC.  
Even if the connection drops temporarily, it continues sending natural-looking estimated heart rate values based on your recent live readings.

<p align="center">
  <img src="../screenshot.png" alt="Plus Keep main screen" width="380">
</p>

## About This App

### Supported Devices

Works with standard **Bluetooth LE (BLE) Heart Rate Service** heart rate monitors.

- Monitors that report battery level via the **Battery Service** also display their remaining battery level.
- Uses the Bluetooth LE capabilities of Windows 10 or Windows 11.
- Your PC requires built-in Bluetooth or a Bluetooth dongle (version 4.0 or later).

Verified on **COOSPO HW706**.

### How to Use

1. Put on your heart rate monitor and turn it on.
2. Launch `plus-keep.exe`, open **Select device** (or **Connect** after the first setup) on the Bluetooth LE card, select your heart rate monitor, and click **Connect**.
   - If your device does not appear in the list, pair it in Windows Bluetooth settings and click **Scan again** (you can also check **Other paired devices** if needed to select it).
   - Once connected successfully, the heart rate monitor is saved; when auto-connect is enabled, it automatically reconnects on next launch or after a connection loss.
3. Wear a compatible avatar and enable **OSC** from the VRChat Action Menu.
   - The default destination is `127.0.0.1:9000`, and the default format is **VRCOSC compatible**.
   - If you run VRCOSC alongside Plus Keep, disable the heart rate module in VRCOSC.

### Main Features and Settings

You can change each option from the gear icon (**Settings**) in the top-right corner.

- **Language**
  - Choose from **Default (system)**, **日本語**, **English**, **简体中文**, **繁體中文**, and **한국어**.
- **Color theme**
  - Choose from six themes: **Default (system)**, **White**, **Black**, **Blue**, **Green**, and **Pink**.
  - When set to system, it uses White or Black according to Windows light/dark mode.
- **Auto-connect**
  - Toggle **Auto-connect to saved monitor** in **Settings**.
  - You can also turn it off via **Turn off auto-connect** in the device selection dialog and connect manually from the list of saved monitors.
- **When disconnected**
  - When **Estimate heart rate from recent readings** is enabled, if the connection drops after at least one live reading, Plus Keep estimates your heart rate using the range and variation of your **Reading history** (1–10 minutes, default 3 minutes) until **Continue estimating for** elapses (**Until reconnected**, or 1 / 5 / 15 / 30 / 60 minutes).
  - Once live readings resume, the display automatically switches back to live data. To stop while estimating, click **Stop** (or **Disconnect** while connected) on the connection card. Heart rate history is kept in memory only while the app is running.
- **Start with VRChat (VRCX)** (for VRCX users)
  - Launch VRCX on Windows once, then turn on **Start with VRChat (VRCX)** in **Settings** and click **Save** to register `Plus Keep (managed).lnk` in VRCX's default Auto-Launch Folder (`%APPDATA%\VRCX\startup`).

- **Settings Location**
  - Settings are saved in `settings.json` in the same folder as the launched EXE.  
  Place the app in a writable folder, and move the EXE and `settings.json` together when relocating it.

## OSC Formats

Select the output format under **Settings** → **VRChat OSC** → **OSC format**.  

| Format | Avatar parameters sent (under `/avatar/parameters/`) |
| --- | --- |
| **VRCOSC compatible** (default) | `VRCOSC/Heartrate/*` (VRCOSC-compatible) |
| **hr-osc compatible** | `hr_percent` (Float: BPM ÷ 200, capped at 1.0), `hr_connected` (Bool: `true` while sending live or estimated readings) |
| **Custom** (advanced) | Configure up to 12 parameters with custom names, types, value mappings, and stop behavior |

To send to the legacy `HR` parameter, select **Custom** and add a parameter named `HR` with type `Int` and value **Current BPM**.

When OSC output stops or the format changes, the previously used parameters are reset to `0` / `false`.  
**Sending** on the main screen indicates that UDP packets are being sent. To verify receipt in VRChat, use **OSC Debug** in VRChat.

### Custom OSC Format

Select **Custom** under **OSC format** and open **Configure…** to configure up to 12 outgoing parameters.

- **Parameter name**: Enter just the avatar parameter name (e.g. `Heart/BPM`) or include `/avatar/parameters/` (up to 72 ASCII characters; no spaces, wildcards, or duplicate addresses).
- **Type**: Choose `Int`, `Float`, or `Bool` (each row sends one value).
- **Value**: Depending on the type, choose **Current BPM**, **Average BPM**, **Ones digit**, **Tens digit**, **Hundreds digit**, **Map BPM to a range**, **BPM is being sent**, **Using live readings**, **Toggle on each beat**, or **Fixed value**. **Map BPM to a range** clamps the input BPM between the lower and upper limits and linearly maps it to the output range, rounding `Int` values to the nearest integer.
- **When sending stops**: Per row, choose **Reset to 0 / false**, **Send a fixed value**, or **Keep the last value without sending**.
- **Preview and test send**: Preview output values for live, estimated, and stopped states inside the editor. While OSC output is stopped on the main screen, you can click **Send test** to send to the destination entered in **Settings**.
- **Applying changes**: Clicking **Apply** in the custom editor updates the draft in **Settings**, and clicking **Save** in **Settings** applies it to live output. Your custom configuration is preserved even if you switch to another format.

## Building (for Developers)

Requires Windows 10 / 11, Rust 1.88 or later, and a Windows linker matching your Rust target. For MSVC targets, use the C++ build tools from Visual Studio Build Tools and the Windows SDK. For GNU targets, add MinGW-w64 `windres` to `PATH` to embed the application icon into the executable.

```powershell
cargo build --release --locked
cargo test --locked
```

The build artifact is output to `target/release/plus-keep.exe`.

## Fonts and Licenses

The embedded display font is a subset of Noto Sans CJK 2.004 distributed under the SIL Open Font License 1.1. When system fonts for each language are installed on Windows, those are preferred.

[Noto Sans CJK](https://github.com/notofonts/noto-cjk) · [Third-Party Licenses](../../THIRD_PARTY_LICENSES.txt)
