# WinMixer

Lightweight native **Windows 11 volume mixer** written in **Rust** (`Win32` + `Direct2D` + `DirectWrite` + `WASAPI`).

- **~322 KB** single standalone `.exe` (no .NET, Electron, or WebView2 runtime)
- **~4 MB private RAM** in idle (GPU render target is released when the flyout closes)
- **0 global mouse hooks** (`WH_MOUSE_LL` is not used — zero cursor overhead even on 8 kHz mice)
- **Native Windows 11 styling** matching your system Dark/Light theme, accent color, rounded DWM corners, and transparency setting

## Install

### Quick Install (PowerShell, no admin required)

```powershell
irm https://raw.githubusercontent.com/hinnde171/WinMixer/main/install.ps1 | iex
```

This downloads the latest `WinMixer.exe` into `%LocalAppData%\Programs\WinMixer`, creates a Start Menu shortcut, registers an uninstaller in **Windows Settings → Apps → Installed apps**, enables autostart, and launches WinMixer.

To skip autostart or launch, pass flags when running locally: `.\install.ps1 -NoAutostart -NoLaunch`.

### Portable (Single `.exe`)

Download `WinMixer.exe` (~322 KB) from the [latest release](https://github.com/hinnde171/WinMixer/releases/latest) and run it directly — no installation or runtime required.

### Uninstall

Remove **WinMixer** from **Windows Settings → Apps → Installed apps**, or run:

```powershell
powershell -ExecutionPolicy Bypass -File "$env:LOCALAPPDATA\Programs\WinMixer\uninstall.ps1"
```

## Features

- **1-click tray flyout** anchored cleanly above the Windows 11 taskbar
- **System volume & default output switcher** via `IPolicyConfig`
- **Per-app volume, mute, and output device routing** via `Windows.Media.Internal.AudioPolicyConfig` (`21H2+` with downlevel fallback)
- **Automatic session grouping** (multiple tabs/sub-sessions from the same executable merge into a single card)
- **Crisp high-DPI app icons** extracted via `IconPath`, UWP (`IShellItemImageFactory`), or executable resources and scaled with WIC
- **Reset button** to restore all app volumes to 100%, unmute, and clear per-app output overrides
- **Dedicated MTA audio worker** so WASAPI callbacks and UI rendering never deadlock or hit cross-apartment COM errors
- **Optional autostart with Windows** (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run`)
- **Single-instance** with automatic tray icon recovery after `explorer.exe` restarts
- **Per-Monitor DPI v2** aware

## Controls

| Action | Behavior |
| --- | --- |
| **Left-click tray icon** | Toggle WinMixer flyout |
| **Middle-click tray icon** | Mute / unmute master volume |
| **Right-click tray icon** | Native context menu (`Open WinMixer`, `More volume settings`, `Start with Windows`, `Exit WinMixer`) |
| **Click / drag sliders** | Set master or per-app volume |
| **Click chevron (`v`) on an app** | Expand per-app `Output device` selector |
| **Mouse wheel inside flyout** | Scrolls the app list vertically (does not change volume) |
| **`Esc` / click outside** | Dismiss flyout |

> Tip: Windows 11 hides new tray icons under `^`. Drag the WinMixer speaker icon onto the taskbar once for permanent 1-click access.

## Build & Test

Requires **Windows 10/11** and the **Rust MSVC toolchain** (`x86_64-pc-windows-msvc`).

```powershell
cargo test --release
cargo build --release
```

The release binary is produced at `target/release/WinMixer.exe`.

## License

[MIT](LICENSE)
