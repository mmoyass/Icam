# Icam — Step 1 Spike: Virtual Camera Detection Test
# Run on Windows 10 to see what virtual camera drivers exist.
# This script checks for:
#   1. OBS Virtual Camera (DirectShow)
#   2. Any other registered DirectShow video capture devices
#   3. Any Media Foundation virtual camera (Win11 only, for reference)
#
# Usage: powershell -ExecutionPolicy Bypass -File test-virtualcam.ps1

Write-Host ""
Write-Host "  ╔══════════════════════════════════════════════╗"
Write-Host "  ║   Icam — Virtual Camera Driver Detection    ║"
Write-Host "  ╚══════════════════════════════════════════════╝"
Write-Host ""

# ── 1. Registered DirectShow filters (video capture) ──────────────
Write-Host "── DirectShow Capture Devices ──"
Write-Host ""

$found = $false
# Query registered COM class video capture sources
$regPaths = @(
    "HKLM:\SOFTWARE\Classes\CLSID",
    "HKLM:\SOFTWARE\WOW6432Node\Classes\CLSID"
)

foreach ($regPath in $regPaths) {
    if (-not (Test-Path $regPath)) { continue }
    
    # Look for entries with "Video Capture" filter type or known virtual cam names
    $subKeys = Get-ChildItem $regPath -ErrorAction SilentlyContinue | Where-Object {
        $name = (Get-ItemProperty $_.PSPath -ErrorAction SilentlyContinue).'(default)'
        $name -match 'Virtual|OBS|Camera|Webcam|Capture'
    }
    
    foreach ($sk in $subKeys) {
        $props = Get-ItemProperty $sk.PSPath -ErrorAction SilentlyContinue
        $name = $props.'(default)'
        if ($name) {
            Write-Host "  Found: $name"
            Write-Host "    CLSID: $($sk.PSChildName)"
            $found = $true
        }
    }
}

if (-not $found) {
    Write-Host "  (no DirectShow virtual capture filters found in registry)"
}

Write-Host ""

# ── 2. Check for OBS Virtual Camera specifically ──────────────────
Write-Host "── OBS Virtual Camera ──"
$obsPaths = @(
    "HKLM:\SOFTWARE\Classes\CLSID\{A3F72BXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}",  # placeholder
    "HKCU:\SOFTWARE\obs-studio"
)
# OBS registers under: HKLM\SOFTWARE\Classes\CLSID\{...} with "Open Broadcaster Software Virtual Camera"
# Also check if obs32.dll / obs64.dll is registered

$obsFilterPaths = Get-ChildItem "HKLM:\SOFTWARE\Classes\CLSID" -ErrorAction SilentlyContinue | ForEach-Object {
    $props = Get-ItemProperty $_.PSPath -ErrorAction SilentlyContinue
    if ($props.'(default)' -match 'OBS|Open Broadcaster') {
        [PSCustomObject]@{ Name = $props.'(default)'; CLSID = $_.PSChildName; Path = $_.PSPath }
    }
}

if ($obsFilterPaths) {
    foreach ($f in $obsFilterPaths) {
        Write-Host "  ✅ $($f.Name)"
        Write-Host "     CLSID: $($f.CLSID)"
        
        # Check InprocServer32 for the DLL path
        $inproc = Get-ItemProperty "$($f.Path)\InprocServer32" -ErrorAction SilentlyContinue
        if ($inproc) {
            Write-Host "     DLL: $($inproc.'(default)')"
        }
    }
} else {
    Write-Host "  ❌ OBS Virtual Camera not found"
    Write-Host "     (Install OBS Studio and enable Virtual Camera once to register it)"
}

Write-Host ""

# ── 3. Windows Camera privacy settings (can the virtual cam appear?) ──
Write-Host "── Camera Privacy Settings ──"
$privacyPath = "HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\webcam"
$privacy = Get-ItemProperty $privacyPath -ErrorAction SilentlyContinue
if ($privacy) {
    if ($privacy.Value -eq "Allow") {
        Write-Host "  ✅ Camera access: Allow"
    } elseif ($privacy.Value -eq "Deny") {
        Write-Host "  ❌ Camera access: Deny (apps won't see any camera)"
    } else {
        Write-Host "  ⚠️  Camera access: $($privacy.Value)"
    }
} else {
    Write-Host "  ⚠️  Camera privacy key not found (may not exist on this Windows version)"
}

# Also check per-device
$nonExcluded = Get-ItemProperty "$privacyPath\NonExcluded" -ErrorAction SilentlyContinue
if ($nonExcluded) {
    Write-Host "  Non-excluded devices: $($nonExcluded.'(default)')"
}

Write-Host ""

# ── 4. List all cameras Windows sees (via WMI) ────────────────────
Write-Host "── Cameras Visible to Windows (WMI) ──"
try {
    $cams = Get-CimInstance -ClassName Win32_PnPEntity -ErrorAction Stop | Where-Object {
        $_.Name -match 'camera|webcam|video' -and $_.PNPClass -match 'Camera|Image'
    }
    if ($cams) {
        foreach ($cam in $cams) {
            Write-Host "  📷 $($cam.Name)  [$($cam.Status)]"
        }
    } else {
        Write-Host "  (no camera devices found via WMI)"
    }
} catch {
    Write-Host "  ⚠️  WMI query failed: $_"
}

Write-Host ""

# ── 5. Check Media Foundation virtual camera support (Win11 only) ──
Write-Host "── Media Foundation Virtual Camera (Win11+ only) ──"
$mfCamPath = "HKLM:\SYSTEM\CurrentControlSet\Control\MediaFoundation"
$mfVer = (Get-ItemProperty "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion" -ErrorAction SilentlyContinue).CurrentBuild
if ([int]$mfVer -ge 22621) {
    Write-Host "  ✅ Windows 11 build $mfVer — MFCreateVirtualCamera available"
} else {
    Write-Host "  ❌ Windows build $mfVer < 22621 — MF virtual camera not available"
    Write-Host "     (This is expected on Windows 10)"
}

Write-Host ""
Write-Host "── Summary ──"
Write-Host "  If OBS Virtual Camera is registered above, run OBS once,"
Write-Host "  go to Tools → Virtual Camera, then re-run this script."
Write-Host "  Then we can test if Icam can feed into it."
Write-Host ""