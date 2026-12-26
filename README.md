# Knob · Sound, simplified.
**0.1.0 development snapshot** — Windows 10/11, x64 Rust/Win32. Controls the installed Voicemeeter Banana engine; does not replace it. No webview, Electron, audio processing engine, internet service or telemetry.

## Build and use
1. Install Voicemeeter Banana from VB-Audio and configure your normal Windows default audio playback device to Voicemeeter Input. Keep your existing strip routing intact (A1 enabled on the strips you listen to).
2. Install stable Rust with the MSVC toolchain and Visual Studio C++ Build Tools (Desktop development with C++). From the extracted Knob folder in PowerShell:
   ```powershell
   cargo test
   cargo build --release
   .\target\release\knob.exe
   ```
   Alternatively run `scripts\build.ps1` subject to your PowerShell execution policy.
3. Open Settings and select two different physical WDM devices. Knob switches the A1 device, **not A2/A3 or Windows' default endpoint**. It does not modify the routing buttons for your strips, or any virtual outputs. If you already use the same physical device on A2/A3, remove it there first to avoid opening it twice.
4. Start with Primary. Unplug it to fail over, reconnect it to restore. A manual selection is respected until you manually choose the other output; on a disconnect it is temporarily replaced by the available device.
5. Ctrl+Alt+S toggles the preferred outputs (S/K/J selectable); volume keys change A1 gain and mute, not the Windows master. Knob's volume range is -60 to 0 dB (0–100% amplitude), deliberately preventing gain boost. Close to tray; use the tray menu to exit. Main screen keyboard shortcuts: 1/2 output, left/right volume, M output mute, I microphone mute. Escape returns from settings or hides the main window.
6. Select the mic hardware input in Settings, then adjust the gate with +/-; the first run preserves your existing gate. The preset is saved after an explicit change and reapplied on connection. Gate is 0–10 on Banana. No EQ, compressor, B1/B2 controls or live audio meters are exposed.

## Startup
Optional current-user installation (no elevation in the app):
```powershell
.\scripts\install.ps1 -Startup
```
This copies the executable into LocalAppData, creates a Start-menu shortcut, and registers an immediate logon task. Disable Banana's original startup entry yourself only if necessary; Knob invokes the SDK's Banana launcher as soon as possible. No CPU priority boost or registry modifications. Internal Banana driver initialization cannot be accelerated by Knob.
For optional Spotify sequencing, disable Spotify's independent startup in Windows/Spotify Settings and enable **Start Spotify after Banana (login)** in Knob. The Spotify URI is launched once after Banana connects and a configured output is confirmed (or no preferred outputs configured). The app never stops an already-running Spotify process. If Banana is unavailable, Spotify waits until audio readiness; start it manually if needed.
To remove Knob, use `scripts\uninstall.ps1`; saved preferences remain in `%LOCALAPPDATA%\Knob\settings.ini`.

## Implementation notes
- Windows Core Audio endpoint notifications are posted to the UI message queue and debounced, with a follow-up scan. Fallback enumeration if callback registration fails. A slow 3-second SDK health/parameter check is retained for engine reconnect and the SDK's cache. No background rendering or benchmarks.
- WDM only in this first snapshot. Preferences retain hardware identifier and name. API selection is by name, with a duplicate-name guard; the active indicator is confirmed by SDK readback rather than blindly set.
- Native GDI interface with double-buffered painting, DPI-aware sizing, tray icon, and a nonactivating timed fade-in/fade-out overlay. No permanent animation render loop. The keyboard hook processes volume/mute keys only while Banana is reachable and the option is enabled; other keys are passed through.
- Optional startup task and Spotify launch are disabled unless configured. The app invokes VB's installed Remote DLL through documented functions; it does not bundle or redistribute the DLL.
- First-run defaults: automatic failover, restore, media keys and auto-launch Banana enabled. No preferred endpoints, gate preset, startup task or Spotify launch configured.

## Verification status
This source snapshot was authored on a Linux workspace with no Rust or Windows compiler and cannot be represented as a tested Windows executable. The provided GitHub Actions workflow builds/tests on Windows when added to a repository. Run the tests and compile before installing. The source includes unit tests for failover, manual preference, dB conversion and Unicode preferences.

### First Windows smoke test (manual, no benchmark)
- Compile and run with Banana installed. Confirm status is connected.
- Choose the two WDM devices, confirm Banana A1 changes and UI confirms selected name.
- Unplug primary, check secondary after debounce. Reconnect primary; verify restoration. Disable restore and repeat. Manually select secondary; verify this choice persists until manually switched.
- Toggle global hotkey in a game. Check volume up/down/mute; confirm the A1 fader changes, overlay appears, and B1/B2 are unchanged. Disconnect Banana; check keyboard returns to normal and reconnect works.
- Confirm gate applies only after explicit adjustment; close and reopen, test Saved state.
- Check close-to-tray, tray menu dismissal, app exit, startup task, optional Spotify delay and 125%/150% display scaling.
- Test on the actual Bluetooth/USB/HDMI devices; device events and driver refresh behavior vary. Duplicate friendly names must be renamed in Windows. A1 changes can briefly interrupt audio. A device name reported by the SDK may take time to update; Knob does not continually force an unconfirmed output.
- Additional main-window animations, installer EXE, and extensive accessibility support are not yet included.

## Reference
- https://github.com/vburel2018/Voicemeeter-SDK
- https://download.vb-audio.com/Download_CABLE/VoicemeeterRemoteAPI.pdf
- https://learn.microsoft.com/en-us/windows/win32/coreaudio/device-events
