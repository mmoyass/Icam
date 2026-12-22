# Icam

Turn your iPhone into a system-wide webcam on your PC over your home WiFi.

- 📡 Streams over LAN (HTTPS/WSS, QR-code pairing, no cloud)
- 📷 Use any camera on your phone (ultra-wide, wide, telephoto, selfie) — adapts to whatever your phone has
- 🔁 Auto + manual orientation (portrait/landscape)
- 🖥️ Resolution presets (720p–4K) + custom resolution, 15–60 fps, quality slider
- 🎥 Virtual camera visible in every app: OBS, Zoom, Teams, browsers...
- ⚙️ Built entirely on GitHub Actions — no local Visual Studio needed

## Status

🚧 Early development. See milestones in the repo issues.

## How it works

```
iPhone (Safari PWA) --5GHz WiFi--> PC (Icam Rust server) --> Virtual Camera Driver --> Any app
```

## Building

Every push to `main` builds via GitHub Actions on a Windows runner.
Download the latest artifacts from the **Actions** tab or releases.

## Requirements

- Windows 10/11 x64
- iPhone with Safari (iOS 15+)
- Both devices on the same LAN (5GHz WiFi strongly recommended)