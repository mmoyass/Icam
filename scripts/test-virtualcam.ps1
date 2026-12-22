# Icam - Step 1 Spike: Virtual Camera Detection Test
# Run on Windows 10 to see what virtual camera drivers exist.
# Usage: powershell -ExecutionPolicy Bypass -File test-virtualcam.ps1

Write-Host ""
Write-Host "  Icam - Virtual Camera Driver Detection"
Write-Host ""

# 1. Registered DirectShow filters (video capture)
Write-Host "-- DirectShow Capture Devices --"
Write-Host ""

$found = $false
$regPaths = @(
    "HKLM:\SOFTWARE\Classes\CLSID",
    "HKLM:\SOFTWARE\WOW6432Node\Classes\CLSID"
)

foreach ($regPath in $regPaths) {
    if (-not (Test-Path $regPath)) { continue }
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

# 2. Check for OBS Virtual Camera specifically
Write-Host "-- OBS Virtual Camera --"
$obsFilterPaths = Get-ChildItem "HKLM:\SOFTWARE\Classes\CLSID" -ErrorAction SilentlyContinue | ForEach-Object {
    $props = Get-ItemProperty $_.PSPath -ErrorAction SilentlyContinue
    if ($props.'(default)' -match 'OBS|Open Broadcaster') {
        [PSCustomObject]@{ Name = $props.'(default)'; CLSID = $_.PSChildName; Path = $_.PSPath }
    }
}

if ($obsFilterPaths) {
    foreach ($f in $obsFilterPaths) {
        Write-Host "  [OK] $($f.Name)"
        Write-Host "       CLSID: $($f.CLSID)"
        $inproc = Get-ItemProperty "$($f.Path)\InprocServer32" -ErrorAction SilentlyContinue
        if ($inproc) {
            Write-Host "       DLL: $($inproc.'(default)')"
        }
    }
} else {
    Write-Host "  [MISSING] OBS Virtual Camera not found"
    Write-Host "     Install OBS Studio and enable Virtual Camera once to register it"
}

Write-Host ""

# 3. Camera privacy settings
Write-Host "-- Camera Privacy Settings --"
$privacyPath = "HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\webcam"
$privacy = Get-ItemProperty $privacyPath -ErrorAction SilentlyContinue
if ($privacy) {
    if ($privacy.Value -eq "Allow") {
        Write-Host "  [OK] Camera access: Allow"
    } elseif ($privacy.Value -eq "Deny") {
        Write-Host "  [BLOCKED] Camera access: Deny (apps won't see any camera)"
    } else {
        Write-Host "  [WARN] Camera access: $($privacy.Value)"
    }
} else {
    Write-Host "  [WARN] Camera privacy key not found"
}

Write-Host ""

# 4. List cameras visible to Windows
Write-Host "-- Cameras Visible to Windows (WMI) --"
try {
    $cams = Get-CimInstance -ClassName Win32_PnPEntity -ErrorAction Stop | Where-Object {
        $_.Name -match 'camera|webcam|video' -and $_.PNPClass -match 'Camera|Image'
    }
    if ($cams) {
        foreach ($cam in $cams) {
            Write-Host "  [CAM] $($cam.Name)  [$($cam.Status)]"
        }
    } else {
        Write-Host "  (no camera devices found via WMI)"
    }
} catch {
    Write-Host "  [WARN] WMI query failed: $_"
}

Write-Host ""

# 5. Media Foundation virtual camera support
Write-Host "-- Media Foundation Virtual Camera (Win11+ only) --"
$mfVer = (Get-ItemProperty "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion" -ErrorAction SilentlyContinue).CurrentBuild
if ([int]$mfVer -ge 22621) {
    Write-Host "  [OK] Windows 11 build $mfVer - MFCreateVirtualCamera available"
} else {
    Write-Host "  [NO] Windows build $mfVer - MF virtual camera not available"
    Write-Host "     (Expected on Windows 10 - will use DirectShow route)"
}

Write-Host ""
Write-Host "-- Summary --"
Write-Host "  If OBS Virtual Camera is registered, run OBS once,"
Write-Host "  go to Tools -> Virtual Camera, then re-run this script."
Write-Host ""