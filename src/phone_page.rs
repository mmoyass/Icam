//! Phone-side web app served to the iPhone over HTTPS.
//!
//! This is the streaming client: captures camera frames at the chosen
//! resolution/fps/quality, applies rotation, and pushes JPEG frames
//! over the WSS connection to the PC.

pub const PHONE_PAGE: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover, user-scalable=no">
<meta name="apple-mobile-web-app-capable" content="yes">
<meta name="apple-mobile-web-app-status-bar-style" content="black-translucent">
<meta name="apple-mobile-web-app-title" content="Icam">
<title>Icam</title>
<style>
  * { margin:0; padding:0; box-sizing:border-box; -webkit-tap-highlight-color:transparent; }
  html,body { height:100%; background:#000; color:#fff; font-family:system-ui,sans-serif;
              overflow:hidden; touch-action:manipulation; }
  #app { display:flex; flex-direction:column; height:100%; }
  #preview { flex:1; position:relative; background:#111; overflow:hidden;
             display:flex; align-items:center; justify-content:center; }
  #preview video { width:100%; height:100%; object-fit:contain; background:#000; }
  #status { position:absolute; top:env(safe-area-inset-top,10px); left:0; right:0;
            text-align:center; padding:8px; background:rgba(0,0,0,.6); font-size:14px;
            pointer-events:none; z-index:5; }
  #controls { background:#1c1c1e; padding:10px 14px calc(10px + env(safe-area-inset-bottom,0px)); }
  .row { display:flex; gap:8px; margin-bottom:8px; align-items:center; }
  .row:last-child { margin-bottom:0; }
  button { flex:1; background:#2c2c2e; color:#fff; border:none; border-radius:10px;
           padding:12px 8px; font-size:15px; font-weight:600; }
  button:active { background:#3a3a3c; }
  button.primary { background:#0a84ff; }
  button.danger { background:#ff453a; }
  select { flex:1; background:#2c2c2e; color:#fff; border:none; border-radius:10px;
           padding:12px 8px; font-size:15px; }
  label { font-size:12px; color:#98989d; min-width:64px; }
  #camSelect { display:none; }
  #stats { font-size:12px; color:#98989d; text-align:center; padding-top:6px; }
  .hidden { display:none !important; }
</style>
</head>
<body>
<div id="app">
  <div id="preview">
    <video id="video" playsinline autoplay muted></video>
    <div id="status">Connecting…</div>
  </div>
  <div id="controls">
    <div class="row" id="camSelect">
      <label>Camera</label>
      <select id="cameraList"></select>
    </div>
    <div class="row">
      <label>Resolution</label>
      <select id="resolution">
        <option value="1280x720">720p</option>
        <option value="1920x1080" selected>1080p</option>
        <option value="2560x1440">1440p</option>
        <option value="3840x2160">4K</option>
      </select>
      <label>FPS</label>
      <select id="fps">
        <option>15</option>
        <option>24</option>
        <option selected>30</option>
        <option>60</option>
      </select>
    </div>
    <div class="row">
      <button id="rotateBtn">⟳ Rotate</button>
      <button id="flipBtn">⇋ Flip</button>
      <button id="startStop" class="primary">Start</button>
    </div>
    <div id="stats">— fps · — Mbps</div>
  </div>
</div>

<script>
const $ = id => document.getElementById(id);
const video = $('video');
const statusEl = $('status');

let ws = null;
let stream = null;
let canvas = null, ctx = null;
let running = false;
let sendTimer = null;
let frameCount = 0, lastStatTime = performance.now();
let rotation = 0;          // 0, 90, 180, 270 (manual override)
let autoRotate = true;     // follow device orientation
let deviceOrientation = 0;
let mirror = false;
let camerasLoaded = false;
let changingCamera = false;
let selectedCameraId = ''; // remembered so re-renders never lose the choice

function setStatus(msg, isError=false) {
  statusEl.textContent = msg;
  statusEl.style.color = isError ? '#ff453a' : '#fff';
  statusEl.classList.toggle('hidden', !msg);
}

// ── Device orientation (auto-rotate) ──
function updateOrientation() {
  if (!autoRotate) return;
  const angle = (screen.orientation && screen.orientation.angle) || window.orientation || 0;
  deviceOrientation = ((angle % 360) + 360) % 360;
  // Preview is rotated with CSS (free/GPU). Stream frames are sent
  // UNROTATED; the PC applies rotation server-side.
  video.style.transform = 'rotate(' + deviceOrientation + 'deg)';
}
window.addEventListener('orientationchange', updateOrientation);
if (screen.orientation) screen.orientation.addEventListener('change', updateOrientation);
updateOrientation();

// ── Camera enumeration ──
let enumerating = false;
async function listCameras() {
  if (enumerating) return;
  enumerating = true;
  try {
    const devices = await navigator.mediaDevices.enumerateDevices();
    const cams = devices.filter(d => d.kind === 'videoinput');
    const sel = $('cameraList');
    // Remember the current choice BEFORE wiping the list.
    const prev = selectedCameraId || sel.value;
    sel.innerHTML = '';
    cams.forEach((c, i) => {
      const opt = document.createElement('option');
      opt.value = c.deviceId;
      opt.textContent = c.label || ('Camera ' + (i+1));
      sel.appendChild(opt);
    });
    // Restore the remembered choice if it still exists — never switch
    // cameras implicitly.
    if (prev && [...sel.options].some(o => o.value === prev)) {
      sel.value = prev;
    } else if (sel.options.length) {
      sel.value = sel.options[0].value;
    }
    selectedCameraId = sel.value;
    $('camSelect').style.display = cams.length > 1 ? 'flex' : 'none';
  } catch(e) { console.warn('cam list', e); }
  finally { enumerating = false; }
}

// ── Start stream ──
async function start() {
  if (running) return;
  setStatus('Requesting camera…');
  try {
    const [w, h] = $('resolution').value.split('x').map(Number);
    const fps = parseInt($('fps').value);
    selectedCameraId = $('cameraList').value || '';
    const deviceId = selectedCameraId || undefined;

    const constraints = {
      video: {
        width: { ideal: w }, height: { ideal: h },
        frameRate: { ideal: fps },
        ...(deviceId ? { deviceId: { exact: deviceId } } : { facingMode: 'environment' })
      },
      audio: false
    };

    stream = await navigator.mediaDevices.getUserMedia(constraints);
    video.srcObject = stream;
    await video.play();

    canvas = document.createElement('canvas');
    ctx = canvas.getContext('2d', { alpha: false });

    connectWebSocket(w, h, fps);
    running = true;
    $('startStop').textContent = 'Stop';
    $('startStop').classList.replace('danger', 'primary');
    scheduleSends();
    if (!camerasLoaded) { await listCameras(); camerasLoaded = true; }
  } catch(e) {
    setStatus('Camera error: ' + e.message, true);
    console.error(e);
  }
}

function stop() {
  running = false;
  if (sendTimer) { clearTimeout(sendTimer); sendTimer = null; }
  if (stream) { stream.getTracks().forEach(t => t.stop()); stream = null; }
  if (ws) { ws.close(); ws = null; }
  video.srcObject = null;
  $('startStop').textContent = 'Start';
  $('startStop').classList.replace('primary', 'danger');
  setStatus('Stopped');
}

// ── WebSocket connection ──
function connectWebSocket(w, h, fps) {
  const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
  ws = new WebSocket(proto + '//' + location.host + '/ws');
  ws.binaryType = 'arraybuffer';

  ws.onopen = () => {
    // Send initial config as JSON text frame
    ws.send(JSON.stringify({
      type: 'config',
      width: w, height: h, fps: fps,
      rotation: currentRotation(),
      mirror: mirror
    }));
    setStatus('Streaming', false);
    setTimeout(() => setStatus(''), 1500);
  };

  ws.onclose = () => {
    if (running) {
      setStatus('Disconnected — retrying…', true);
      setTimeout(() => { if (running) connectWebSocket(w, h, fps); }, 2000);
    }
  };
  ws.onerror = () => { /* onclose follows */ };
}

function currentRotation() {
  return autoRotate ? deviceOrientation : rotation;
}

// ── Frame capture & send ──
// IMPORTANT: frames are sent WITHOUT rotation/mirror. Rotating a 4K frame in
// JS on every send is far too slow; the PC applies rotation/mirror server-side
// (cheap). The phone preview is rotated with CSS (GPU, free).
let sendingBusy = false;

function scheduleSends() {
  if (!running) return;
  const fps = parseInt($('fps').value);
  const interval = 1000 / fps;

  sendTimer = setTimeout(() => {
    captureAndSend();
    scheduleSends();
  }, interval);
}

function captureAndSend() {
  if (!video.videoWidth || !ws || ws.readyState !== 1) return;
  // Backpressure: skip this frame if the previous one is still encoding/sending
  if (sendingBusy) return;
  sendingBusy = true;

  canvas.width = video.videoWidth;
  canvas.height = video.videoHeight;

  ctx.save();
  ctx.drawImage(video, 0, 0);
  ctx.restore();

  // JPEG quality: 0.8 is a good default for WiFi.
  canvas.toBlob(blob => {
    sendingBusy = false;
    if (!blob || !ws || ws.readyState !== 1) return;
    blob.arrayBuffer().then(buf => {
      ws.send(buf);
      frameCount++;
    }).catch(() => { sendingBusy = false; });
  }, 'image/jpeg', 0.8);
}

// ── Stats ──
setInterval(() => {
  const now = performance.now();
  const dt = (now - lastStatTime) / 1000;
  const fpsNow = frameCount / dt;
  const [rw,rh] = $('resolution').value.split('x');
  const real = video.videoWidth ? video.videoWidth + '×' + video.videoHeight : '—';
  const req = rw + '×' + rh;
  $('stats').textContent = fpsNow.toFixed(1) + ' fps · capture ' + real +
    (real !== req ? ' (req ' + req + ')' : '') +
    (autoRotate ? ' · auto-rotate' : ' · manual ' + rotation + '°');
  frameCount = 0;
  lastStatTime = now;
}, 1000);

// ── UI handlers ──
$('startStop').onclick = () => running ? stop() : start();

function sendConfig() {
  if (ws && ws.readyState === 1 && running) {
    ws.send(JSON.stringify({
      type: 'config',
      rotation: currentRotation(),
      mirror: mirror
    }));
  }
  // Keep the phone preview aligned with the frame orientation the PC will use.
  video.style.transform = 'rotate(' + currentRotation() + 'deg)';
}

$('rotateBtn').onclick = () => {
  autoRotate = !autoRotate;
  $('rotateBtn').textContent = autoRotate ? '⟳ Auto' : '⟳ Manual';
  if (!autoRotate) rotation = (rotation + 90) % 360;
  sendConfig();
};

$('flipBtn').onclick = () => {
  mirror = !mirror;
  sendConfig();
};

// Rebuild camera list when devices change (e.g. after permission granted),
// but never auto-switch the active camera.
if (navigator.mediaDevices.addEventListener) {
  navigator.mediaDevices.addEventListener('devicechange', () => { if (camerasLoaded) listCameras(); });
}

// Camera change is explicit (user taps the dropdown). We restart the stream
// with the chosen deviceId. The `changingCamera` flag prevents any feedback
// loop from list re-renders touching the select.
$('cameraList').addEventListener('change', (ev) => {
  if (changingCamera || !running) return;
  changingCamera = true;
  selectedCameraId = ev.target.value;
  stop();
  setTimeout(() => { changingCamera = false; start(); }, 300);
});
$('resolution').onchange = () => { if (running) { stop(); setTimeout(start, 300); } };
$('fps').onchange = () => { if (running) { stop(); setTimeout(start, 300); } };

// Keep screen awake (Wake Lock API where supported)
let wakeLock = null;
async function requestWakeLock() {
  try { wakeLock = await navigator.wakeLock.request('screen'); } catch(e) { /* not supported */ }
}
document.addEventListener('visibilitychange', () => {
  if (document.visibilityState === 'visible' && running) requestWakeLock();
});

// Auto-start disabled: iOS requires a user tap for camera access.
// The user must press Start.
setStatus('Tap Start to begin');
</script>
</body>
</html>"#;