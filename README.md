# Knob

Knob is a native Windows 10/11 x64 controller for Voicemeeter Banana. It uses VB-Audio’s installed Remote API and keeps your audio processing in Banana.

## Install and configure

1. Install Voicemeeter Banana and route Windows playback to Voicemeeter Input. Enable A1 on the strips you want to hear.
2. Run `Knob-Setup-Windows-x64.exe` from [GitHub Releases](https://github.com/Knoski50/Knob/releases). Select **Start Knob at Windows sign-in** if you want it to start in the tray. You can change this later with **Early startup** in Settings. The standalone `knob.exe` can also run directly.
3. In **Settings**, choose two distinct physical WDM outputs. Knob controls A1. Keep those devices free of conflicting assignments on A2 and A3.
4. Choose the preferred output on the main screen. If it disconnects, automatic failover uses the available output. With **Restore preferred output** enabled, Knob switches back when the preferred device returns.
5. Click, drag, or scroll the master waveform to control Voicemeeter A1. Knob displays Banana’s confirmed gain and mute state. Settings includes the volume increment and overlay corner.
   - Default global controls are Alt+Numpad Plus / Minus for volume, Alt+Numpad 0 for mute, Alt+K to show or hide Knob, and Ctrl+Alt+S to switch outputs.
   - Open **Settings → Keybinds**, select a shortcut, and press the new key combination. Use **Clear** to disable a shortcut or Esc to cancel recording. Ordinary single keys are global and can interrupt typing or gaming.
   - Media keys control A1 while Banana is connected and media capture is enabled. On the main screen, 1/2 select an output, Left/Right adjust volume, M toggles A1 mute, and I toggles microphone mute.
6. Select a microphone hardware input in Settings. Adjust the noise gate with −/+ to save a preset that Knob reapplies when it connects. The available range is 0–10.
7. Use the **B2** toggle next to microphone mute to route the selected hardware input to B2. The **Spotify** card controls B2 on hardware input 3, where VB-CABLE is connected. If input 3 is also selected as the microphone, both controls display the same route. Knob reads the existing routes on connection and writes B2 only when you click one of the toggles.

## Volume profiles and colour

The Spotify waveform controls hardware input 3 (VB-CABLE). Master volume controls A1. The primary output has a red boost range up to +12 dB beyond 100% (0 dB). When switching outputs, Knob restores both volumes by device ID. Set first-use defaults in Settings. Spotify input gain also affects the shared B2 mix when that input is routed to B2.

Knob follows the Windows accent colour. Enable **Fixed electric blue** in Settings to keep the blue palette.

## Early startup

Knob registers one per-user Task Scheduler task with an immediate logon trigger. It runs in the interactive session at limited privileges and works on battery or AC. Enabling or disabling the task also cleans up Knob’s previous startup shortcut and legacy task for this installation. Windows still controls when the logon trigger runs.

The background launch requests Banana before creating Knob’s windows and stays in the tray. Keep **Start Banana automatically** enabled for Knob to launch it. If you also configured Banana to launch independently, disable that startup entry in Windows or Banana to avoid two separate launch requests. Knob leaves third-party startup entries alone.

For Spotify sequencing, enable **Start Spotify after Banana (login)** and disable Spotify’s independent startup entry. Knob waits for a reported A1 sample rate and, when configured, confirmation of the preferred or failover output before opening Spotify.

Closing the main window sends Knob to the tray. Use **Exit** in its tray menu before updating or uninstalling. Uninstall through Windows **Installed apps**. The installer manages Knob’s executable and shortcuts, and leaves Voicemeeter settings and Knob preferences in place. Knob stores its preferences at `%LOCALAPPDATA%\Knob\settings.ini`.

## Build

Install stable Rust with the `x86_64-pc-windows-msvc` target and Visual Studio Build Tools with **Desktop development with C++**. From PowerShell, run:

```powershell
cargo test --locked --target x86_64-pc-windows-msvc
cargo build --locked --release --target x86_64-pc-windows-msvc
```

The release executable is at `target\x86_64-pc-windows-msvc\release\knob.exe`. Build the installer with Inno Setup 6 by passing `scripts\installer.iss` to `ISCC.exe`. GitHub Actions runs the same build and uploads the executable and installer.

## Runtime and Windows smoke checks

Knob uses Direct2D and DirectWrite for rendering, Core Audio device notifications and the Voicemeeter Remote DLL. A three-second health check handles reconnects and refreshes the SDK cache. During startup and output confirmation, Knob briefly checks readiness more frequently. The overlay paints and animates on demand. A1 output identity is based on SDK readback. Choose distinct WDM friendly names because Banana selects outputs by name.

GitHub Actions exercises the routing and preferences unit tests, installer, migration and registration of the logon task, task launch, and single-instance enforcement. Check these separately on a Windows PC with Banana and the intended audio devices:

- Select both WDM devices and confirm the selected device in Banana’s A1 menu. Unplug and reconnect each device and verify failover and restoration.
- Test the global hotkey and media keys, A1 gain and mute, microphone mute, and the saved gate preset. Restart Banana and confirm reconnect.
- Change both B2 routes in Banana, then confirm Knob updates. Switch each route in Knob and check the corresponding hardware strip in Banana.
- Record and clear keybinds, hold a volume shortcut, and compare Knob’s volume, mute, and overlay with Banana. Change A1 directly in Banana to check external synchronization.
- Check window dragging and snapping, tray controls, the click-through overlay on mixed-DPI monitors, startup at login, and Spotify sequencing.
