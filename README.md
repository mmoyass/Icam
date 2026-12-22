# Icam

Turn your iPhone into a system-wide webcam on your PC over your home WiFi.

- 📡 Streams over LAN (HTTPS/WSS, QR-code pairing, no cloud)
- 📷 Use any camera on your phone (ultra-wide, wide, telephoto, selfie) — adapts to whatever your phone has
- 🔁 Auto + manual orientation (portrait/landscape)
- 🖥️ Resolution presets (720p–4K) + custom resolution, 15–60 fps, quality slider
- 🎥 Virtual camera visible in apps on Windows 10 and 11
- ⚙️ Built entirely on GitHub Actions — no local Visual Studio needed

## Supported virtual camera backends

| OS | Backend | Notes |
|---|---|---|
| Windows 11 22H2+ | **Media Foundation Virtual Camera** (MFCreateVirtualCamera) | Appears in all apps including UWP |
| Windows 10 / older Win11 | **DirectShow Virtual Camera** (Softcam-based) | Works in DirectShow apps; browsers may need the MF↔DS bridge |

The launcher auto-detects your OS and picks the best backend. Override with:
```
icam.exe --backend mf      # force Media Foundation
icam.exe --backend dshow   # force DirectShow
```

## Quick start (Windows)

1. Download the latest release from the [releases page](../../releases)
2. Extract `icam.exe`, `softcam.dll`, and `softcam-installer.exe` to a folder
3. **Register the virtual camera driver** (one-time, needs admin):
   ```
   softcam-installer.exe register <path-to>\softcam.dll
   ```
4. Run `icam.exe` — it shows the launcher with your detected backend
5. Open the iPhone web UI (URL shown in the launcher) and connect

### Demo mode (test without iPhone)

```
icam.exe --demo
```
Creates a 320×240 test camera with a bouncing-balls pattern. Open any app
and select "DirectShow Softcam" as the camera to verify the driver works.

## Building from source

Everything is built via GitHub Actions on every push. Download the artifacts
from the Actions tab, or:

- `icam.exe` — the server + launcher (Rust)
- `softcam.dll` + `softcam.h` — the DirectShow virtual camera driver (vendored, MIT)
- `softcam-installer.exe` — registers/unregisters the driver

## Architecture

```
iPhone (Safari PWA) --5GHz WiFi--> Icam Rust server --> Virtual Camera --> Any app
                                        |
                                   softcam.dll (DirectShow) or
                                   MFCreateVirtualCamera (Win11)
```

## Project structure

```
icam/
├── src/                  Rust server + launcher
│   ├── main.rs           Server, WS intake, launcher UI, demo mode
│   └── softcam_ffi.rs    Rust FFI bindings for softcam.dll
├── vendor/softcam/       Vendored softcam (MIT license) - DirectShow filter
├── CMakeLists.txt        Builds softcam.dll + installer via CMake
├── build.rs              Tells cargo to link softcam.lib
├── .github/workflows/    CI: builds everything on Windows runner
└── scripts/              Test/diagnostic scripts
```

## Status

🚧 **Step 1 spike complete** — virtual camera driver builds, registers, and
creates cameras via CI on GitHub Actions. Next: iPhone web app + frame pipeline.

## License

MIT (the vendored softcam library is also MIT, by tshino)