//! Icam — shared types, backend detection, settings, driver registration.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

// ── Backend ────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    /// Windows 11 22H2+ Media Foundation Virtual Camera
    Mf,
    /// DirectShow filter (softcam-based) — Win10 + Win11
    Dshow,
}

impl Backend {
    pub fn label(self) -> &'static str {
        match self {
            Backend::Mf => "Media Foundation Virtual Camera (Windows 11)",
            Backend::Dshow => "DirectShow Virtual Camera (Softcam)",
        }
    }
}

/// Windows build number, cached.
pub fn windows_build() -> u32 {
    use std::sync::OnceLock;
    static BUILD: OnceLock<u32> = OnceLock::new();
    *BUILD.get_or_init(|| {
        let out = std::process::Command::new("cmd")
            .args(["/C", "ver"])
            .output();
        let stdout = out
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default();
        stdout
            .lines()
            .find_map(|line| {
                let line = line.trim();
                let v = line
                    .strip_prefix("Microsoft Windows [Version ")?
                    .trim_end_matches(']');
                v.split('.').nth(2)?.parse::<u32>().ok()
            })
            .unwrap_or(0)
    })
}

/// Best backend for this OS automatically.
pub fn detect_backend() -> Backend {
    if windows_build() >= 22621 {
        Backend::Mf
    } else {
        Backend::Dshow
    }
}

/// User choice: auto-detect or force a specific backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum BackendChoice {
    #[default]
    Auto,
    Mf,
    Dshow,
}

impl BackendChoice {
    pub fn resolve(self) -> Backend {
        match self {
            BackendChoice::Auto => detect_backend(),
            BackendChoice::Mf => Backend::Mf,
            BackendChoice::Dshow => Backend::Dshow,
        }
    }
}

// ── Settings ───────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub backend_choice: BackendChoice,
    /// Server port (default 8765)
    #[serde(default = "default_port")]
    pub port: u16,
    /// Start server automatically when app opens
    #[serde(default = "default_true")]
    pub autostart_server: bool,
    /// Start the demo/test camera when no phone is connected
    #[serde(default)]
    pub demo_when_idle: bool,
}

fn default_port() -> u16 {
    8765
}
fn default_true() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            backend_choice: BackendChoice::Auto,
            port: default_port(),
            autostart_server: default_true(),
            demo_when_idle: false,
        }
    }
}

impl Settings {
    pub fn path() -> PathBuf {
        let mut p = dirs_fallback();
        p.push("Icam");
        p.push("settings.json");
        p
    }

    pub fn load() -> Self {
        std::fs::read(Self::path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, json);
        }
    }
}

/// %APPDATA% (falls back to home on non-Windows)
pub fn dirs_fallback() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        PathBuf::from(appdata)
    } else {
        std::env::var("HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("."))
    }
}

// ── Driver registration (softcam.dll) ──────────────────────────────

/// Locate softcam.dll: next to the exe first, then PATH.
pub fn find_softcam_dll() -> Option<PathBuf> {
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let candidate = exe_dir.join("softcam.dll");
    if candidate.exists() {
        return Some(candidate);
    }
    None
}

/// Register softcam.dll as a DirectShow filter (needs admin).
/// Returns Ok(()) on success or Err(message).
pub fn register_driver(dll_path: &PathBuf) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use winreg::enums::*;
        use winreg::RegKey;

        // The softcam filter CLSID {AEF3B972-5FA5-4647-9571-358EB472BC9E}
        // and filter name "DirectShow Softcam"
        let clsid = "{AEF3B972-5FA5-4647-9571-358EB472BC9E}";

        // 1. Register the COM server (InprocServer32)
        let hkcr = RegKey::predef(HKEY_CLASSES_ROOT);
        let (clsid_key, _) = hkcr
            .create_subkey(&format!("CLSID\\{clsid}"))
            .map_err(|e| format!("CLSID key: {e}"))?;
        clsid_key
            .set_value("", &"DirectShow Softcam")
            .map_err(|e| format!("name: {e}"))?;

        let (inproc, _) = clsid_key
            .create_subkey("InprocServer32")
            .map_err(|e| format!("InprocServer32: {e}"))?;
        inproc
            .set_value("", &dll_path.to_string_lossy().to_string())
            .map_err(|e| format!("dll path: {e}"))?;
        inproc
            .set_value("ThreadingModel", &"Both")
            .map_err(|e| format!("threading: {e}"))?;

        // 2. Register in Video Input Device category so camera apps see it.
        //    VideoInputDeviceCategory CLSID: {860BB310-5D01-11d0-BD3B-00A0C911CE86}
        let cat = "{860BB310-5D01-11d0-BD3B-00A0C911CE86}";
        let (inst, _) = hkcr
            .create_subkey(&format!("CLSID\\{cat}\\Instance\\{clsid}"))
            .map_err(|e| format!("instance: {e}"))?;
        inst.set_value("FriendlyName", &"DirectShow Softcam")
            .map_err(|e| format!("friendly: {e}"))?;

        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = dll_path;
        Err("Driver registration is only supported on Windows".into())
    }
}

/// Unregister softcam.dll.
pub fn unregister_driver() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use winreg::enums::*;
        use winreg::RegKey;

        let clsid = "{AEF3B972-5FA5-4647-9571-358EB472BC9E}";
        let cat = "{860BB310-5D01-11d0-BD3B-00A0C911CE86}";
        let hkcr = RegKey::predef(HKEY_CLASSES_ROOT);

        // Remove instance registration (category)
        let _ = hkcr.delete_subkey_all(&format!("CLSID\\{cat}\\Instance\\{clsid}"));
        // Remove the CLSID itself
        let _ = hkcr.delete_subkey_all(&format!("CLSID\\{clsid}"));

        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("Driver registration is only supported on Windows".into())
    }
}

/// Check if the driver appears registered.
pub fn is_driver_registered() -> bool {
    #[cfg(target_os = "windows")]
    {
        use winreg::enums::*;
        use winreg::RegKey;
        let clsid = "{AEF3B972-5FA5-4647-9571-358EB472BC9E}";
        let cat = "{860BB310-5D01-11d0-BD3B-00A0C911CE86}";
        let hkcr = RegKey::predef(HKEY_CLASSES_ROOT);
        hkcr.open_subkey(&format!("CLSID\\{cat}\\Instance\\{clsid}")).is_ok()
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}