# Knob

Knob is a native Windows 10/11 x64 controller for Voicemeeter Banana. It uses VB-Audio’s installed Remote API and keeps your audio processing in Banana.

## Install and configure

1. Install Voicemeeter Banana and route Windows playback to Voicemeeter Input. Enable A1 on the strips you want to hear.
2. Run `Knob-Setup-Windows-x64.exe` from [GitHub Releases](https://github.com/Knoski50/Knob/releases). Select **Start Knob at Windows sign-in** if you want it to start in the tray. The standalone `knob.exe` can also run directly.
3. In **Settings**, choose two distinct physical WDM outputs. Knob controls A1. Keep those devices free of conflicting assignments on A2 and A3.
4. Choose the preferred output on the main screen. If it disconnects, automatic failover uses the available output. With **Restore preferred output** enabled, Knob switches back when the preferred device returns.
5. Use Ctrl+Alt+S to switch outputs. Settings can change the key to K or J. System volume and mute keys control A1 while Banana is connected and media capture is enabled. On the main screen, 1/2 select an output, Left/Right adjust volume, M toggles A1 mute, and I toggles microphone mute.
6. Select a microphone hardware input in Settings. Adjust the noise gate with −/+ to save a preset that Knob reapplies when it connects. The available range is 0–10.
7. To launch Spotify at login once Banana is ready, enable **Start Spotify after Banana (login)** and disable Spotify’s separate startup entry. Knob waits for Banana and, when preferred devices are configured, confirmation of an available A1 output.

Closing the main window sends Knob to the tray. Use **Exit** in its tray menu before updating or uninstalling. Uninstall through Windows **Installed apps**. The installer manages Knob’s executable and shortcuts, and leaves Voicemeeter settings and Knob preferences in place. Knob stores its preferences at `%LOCALAPPDATA%\Knob\settings.ini`.

## Build

Install stable Rust with the `x86_64-pc-windows-msvc` target and Visual Studio Build Tools with **Desktop development with C++**. From PowerShell, run:

```powershell
cargo test --locked --target x86_64-pc-windows-msvc
cargo build --locked --release --target x86_64-pc-windows-msvc
```

The release executable is at `target\x86_64-pc-windows-msvc\release\knob.exe`. Build the installer with Inno Setup 6 by passing `scripts\installer.iss` to `ISCC.exe`. GitHub Actions runs the same build and uploads the executable and installer.

## Runtime and Windows smoke checks

Knob uses native GDI, Core Audio device notifications and the Voicemeeter Remote DLL. A three-second health check handles reconnects and refreshes the SDK cache. The overlay paints and animates on demand. A1 output identity is based on SDK readback. Choose distinct WDM friendly names because Banana selects outputs by name.

GitHub Actions exercises the routing and preferences unit tests, installer, executable startup and single-instance enforcement. Check these separately on a Windows PC with Banana and the intended audio devices:

- Select both WDM devices and confirm the selected device in Banana’s A1 menu. Unplug and reconnect each device and verify failover and restoration.
- Test the global hotkey and media keys, A1 gain and mute, microphone mute, and the saved gate preset. Restart Banana and confirm reconnect.
- Check tray controls, the overlay on mixed-DPI monitors, startup at login, and Spotify sequencing.
