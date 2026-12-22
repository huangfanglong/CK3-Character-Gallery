const assert = require('node:assert/strict');
const { spawn, spawnSync } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { setTimeout: delay } = require('node:timers/promises');
const electron = require('electron');

/* Runs the real app over a game window with a title bar and compares every saved portrait with
   the screen pixels that were under the dock's frame. Electron records its own windows without
   a title bar and the windows of other programs with one, so both are framed. Pass --ck3 to
   measure the CK3 that is running now instead. That shows it for a few seconds and only reads
   its picture. */
const RUNNING_CK3 = process.argv.includes('--ck3');
const DNA = 'framing_check={ genes={ hair_color={ 1 2 3 4 } } }';
const PORTRAIT_SIZE = 450;
const SEARCH_DISTANCE = 48;
/* With --ck3, the user can take half a minute to bring CK3 to the front. */
const TIME_LIMIT_MS = RUNNING_CK3 ? 120_000 : 60_000;
const FRAMES = { 'the largest frame': null, 'a small frame near the title bar': { centerX: .22, centerY: .2, size: .34 } };
/* Every spot looks different, so a portrait shows exactly where it was taken. */
const PICTURE = `<title>Crusader Kings III</title><style>body{margin:0;overflow:hidden}canvas{display:block;width:100vw;height:100vh}</style><canvas></canvas><script>
  const canvas = document.querySelector('canvas');
  onresize = () => {
    canvas.width = innerWidth * devicePixelRatio; canvas.height = innerHeight * devicePixelRatio;
    const context = canvas.getContext('2d');
    let seed = 7;
    for (let y = 0; y < canvas.height; y += 12) for (let x = 0; x < canvas.width; x += 12) {
      seed = seed * 48271 % 2147483647;
      context.fillStyle = 'rgb(' + [seed % 256, (seed >> 8) % 256, (seed >> 16) % 256] + ')';
      context.fillRect(x, y, 12, 12);
    }
  };
  onresize();
</script>`;

function runInElectron() {
  if (process.platform !== 'win32') return console.log('Dock framing check skipped outside Windows.');
  const scratch = fs.mkdtempSync(path.join(os.tmpdir(), 'ck3-dock-framing-'));
  const environment = { ...process.env, CK3_FRAMING_SCRATCH: scratch, CK3_GALLERY_TEST_DATA_DIRECTORY: path.join(scratch, 'archive') };
  delete environment.ELECTRON_RUN_AS_NODE;
  try {
    const result = spawnSync(electron, [__filename, ...process.argv.slice(2)], { stdio: 'inherit', env: environment });
    if (result.error) throw result.error;
    process.exitCode = result.status ?? 1;
  } finally {
    try { fs.rmSync(scratch, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }); } catch {}
  }
}

async function openStandIn() {
  const { workArea } = electron.screen.getPrimaryDisplay();
  const window = new electron.BrowserWindow({ x: workArea.x + 80, y: workArea.y + 60, width: 900, height: 660, show: false, alwaysOnTop: true });
  window.removeMenu();
  await window.loadURL(`data:text/html,${encodeURIComponent(PICTURE)}`);
  window.showInactive();
  return window;
}

function windowHandle(window) { return window.getNativeWindowHandle().readBigUInt64LE(0); }

function openStandInOfAnotherProgram(scratch) {
  const child = spawn(process.execPath, [__filename], { env: { ...process.env, CK3_FRAMING_STAND_IN: path.join(scratch, 'stand-in') }, stdio: ['ignore', 'pipe', 'ignore'] });
  const handle = new Promise((resolve, reject) => {
    let output = '';
    child.stdout.on('data', (chunk) => {
      output += chunk;
      const match = /WINDOW (\d+)/.exec(output);
      if (match) resolve(BigInt(match[1]));
    });
    child.once('exit', () => reject(new Error('The stand-in window closed early.')));
  });
  return { child, handle };
}

async function waitFor(label, check, timeoutMs = 15_000) {
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    const value = await check();
    if (value) return value;
    if (Date.now() > deadline) throw new Error(`Timed out waiting for ${label}.`);
    await delay(50);
  }
}

function savedPortraits(directory) {
  return fs.readdirSync(directory, { recursive: true }).filter((name) => /\.png$/i.test(name)).map((name) => path.join(directory, name));
}

/* The dock hides itself from every capture, so this is the game picture the user sees. */
async function screenPicture(display) {
  const size = { width: Math.round(display.size.width * display.scaleFactor), height: Math.round(display.size.height * display.scaleFactor) };
  const sources = await electron.desktopCapturer.getSources({ types: ['screen'], thumbnailSize: size });
  const source = sources.find((item) => item.display_id === String(display.id)) || sources[0];
  return { ...source.thumbnail.getSize(), pixels: source.thumbnail.toBitmap() };
}

/* Finds where the portrait really came from, compared with the frame. Each quarter is matched
   on its own, so a wrong size shows up as well as a wrong position. The points are irregular:
   an even grid can fall into step with a pattern and hide a shift. */
function framingError(portrait, picture, frame, limit) {
  const step = frame.size / PORTRAIT_SIZE;
  let seed = 11;
  const random = (limit) => { seed = seed * 48271 % 2147483647; return seed % limit; };
  const difference = (points, shiftX, shiftY) => {
    let total = 0;
    for (const [x, y] of points) {
      const column = Math.round(frame.x + (x + .5) * step - .5) + shiftX;
      const row = Math.round(frame.y + (y + .5) * step - .5) + shiftY;
      if (column < 0 || row < 0 || column >= picture.width || row >= picture.height) return Infinity;
      const from = (y * PORTRAIT_SIZE + x) * 4;
      const to = (row * picture.width + column) * 4;
      for (let channel = 0; channel < 3; channel += 1) total += Math.abs(portrait[from + channel] - picture.pixels[to + channel]);
    }
    return total / points.length / 3;
  };
  const quarters = [[0, 0], [1, 0], [0, 1], [1, 1]].map(([right, lower]) => {
    const points = Array.from({ length: 600 }, () => [right * 225 + 12 + random(201), lower * 225 + 12 + random(201)]);
    let best = { x: 0, y: 0, difference: difference(points, 0, 0) };
    const shifts = [];
    for (let y = -SEARCH_DISTANCE; y <= SEARCH_DISTANCE; y += 1) {
      for (let x = -SEARCH_DISTANCE; x <= SEARCH_DISTANCE; x += 1) {
        const shift = { x, y, difference: difference(points, x, y) };
        /* A shift beyond the screen has nothing to compare with and says nothing. */
        if (shift.difference === Infinity) continue;
        if (shift.difference < best.difference) best = shift;
        shifts.push(shift);
      }
    }
    const apart = shifts.filter(({ x, y }) => Math.max(Math.abs(x - best.x), Math.abs(y - best.y)) > limit);
    return { ...best, elsewhere: Math.min(...apart.map((shift) => shift.difference)) };
  });
  return {
    quarters,
    pixels: Math.max(...quarters.flatMap(({ x, y }) => [Math.abs(x), Math.abs(y)])),
    /* A picture that is flat, even in one direction only, or that repeats itself fits just as
       well in another place. It cannot show where the portrait came from. */
    clear: quarters.every((quarter) => quarter.elsewhere > quarter.difference * 1.2 + .5),
  };
}

/* The measurement itself, on pictures with a known error: found in a detailed one, and
   never overlooked in one that cannot show it. */
function checkMeasurement() {
  const width = 640;
  const origin = 95;
  const measure = (shade, errorX, errorY) => {
    const pixels = Buffer.alloc(width * width * 4, 255);
    for (let y = 0; y < width; y += 1) for (let x = 0; x < width; x += 1) pixels.fill(shade(x, y), (y * width + x) * 4, (y * width + x) * 4 + 3);
    const portrait = Buffer.concat(Array.from({ length: PORTRAIT_SIZE }, (_, row) => {
      const start = ((origin + errorY + row) * width + origin + errorX) * 4;
      return pixels.subarray(start, start + PORTRAIT_SIZE * 4);
    }));
    return framingError(portrait, { width, height: width, pixels }, { x: origin, y: origin, size: PORTRAIT_SIZE }, 2);
  };
  const blocks = (x, y) => (Math.floor(x / 12) * 7919 + Math.floor(y / 12) * 104729) % 251;
  for (const [errorX, errorY] of [[0, 0], [24, 0], [0, 24]]) {
    const { clear, pixels } = measure(blocks, errorX, errorY);
    assert.deepEqual({ clear, pixels }, { clear: true, pixels: Math.max(errorX, errorY) }, 'The measurement misses a known error.');
  }
  const unclear = { flat: () => 90, 'flat from top to bottom': (x) => x % 256, 'flat from left to right': (_x, y) => y % 256, striped: (x) => Math.floor(x / 12) % 2 * 200 };
  for (const [name, shade] of Object.entries(unclear)) assert.equal(measure(shade, 24, 24).clear, false, `A ${name} picture cannot show an error.`);
}

/* Whether a video shows a whole window, or only the picture inside its title bar and borders. */
function recordedWithTitleBar(video, { bounds, clientBounds }) {
  const proportions = video.width / video.height;
  return Math.abs(proportions - bounds.width / bounds.height) < Math.abs(proportions - clientBounds.width / clientBounds.height);
}

async function framePortrait({ dock, gallery, archive, crop }) {
  const inDock = (code) => dock.webContents.executeJavaScript(code, true);
  const command = async (type, payload = {}) => {
    const result = await inDock(`dockBridge.command(${JSON.stringify(type)}, ${JSON.stringify(payload)})`);
    assert.ok(result?.ok && (type === 'dismiss' || !result.cancelled), `The dock could not ${type}: ${result?.error || 'it was cancelled'}`);
  };
  await command('quick-add');
  const draftId = await waitFor('the draft', () => inDock("dockState.mode === 'draft' && dockState.draftId"));
  await command('create-record', { draftId, name: 'Framing check', frame: true, collection: await inDock('dockState.collection') });
  await waitFor('the portrait frame', () => inDock("dockState.mode === 'framing' && !dockState.busy && Boolean(document.querySelector('#portrait-reticle'))"));
  if (crop) {
    await command('crop-change', { draftId, crop });
    await waitFor('the moved frame', () => inDock(`Math.abs(dockState.crop.size - ${crop.size}) < .01`));
  }
  await delay(400);
  const video = await gallery.webContents.executeJavaScript('({ width: state.captureSession.video.videoWidth, height: state.captureSession.video.videoHeight })');
  const reticle = await inDock("(({ x, y, width }) => ({ x, y, width }))(document.querySelector('#portrait-reticle').getBoundingClientRect())");
  const content = dock.getContentBounds();
  const display = electron.screen.getDisplayMatching(content);
  const origin = { x: content.x - display.bounds.x, y: content.y - display.bounds.y };
  const frame = { x: (origin.x + reticle.x) * display.scaleFactor, y: (origin.y + reticle.y) * display.scaleFactor, size: reticle.width * display.scaleFactor };
  const picture = await screenPicture(display);
  const known = new Set(savedPortraits(archive));
  await command('snapshot', { draftId });
  await waitFor('the saved portrait', () => inDock("dockState.mode === 'success'"));
  const [file] = savedPortraits(archive).filter((name) => !known.has(name));
  const portrait = electron.nativeImage.createFromPath(file);
  assert.deepEqual(portrait.getSize(), { width: PORTRAIT_SIZE, height: PORTRAIT_SIZE });
  await command('dismiss');
  await waitFor('the compact dock', () => inDock("dockState.mode === 'compact'"));
  const limit = 2 * display.scaleFactor;
  return { video, frame, limit, ...framingError(portrait.toBitmap(), picture, frame, limit) };
}

let giveFocusBack = () => {};

async function main() {
  const { app, BrowserWindow } = electron;
  const scratch = process.env.CK3_FRAMING_SCRATCH;
  const archive = process.env.CK3_GALLERY_TEST_DATA_DIRECTORY;
  assert.ok(scratch && archive?.startsWith(scratch), 'Start this check with Node, so that it never touches a real archive.');
  fs.mkdirSync(archive, { recursive: true });
  fs.writeFileSync(path.join(archive, 'ui-settings.json'), JSON.stringify({ enabled: true, liveLink: { decision: 'declined', enabled: false } }));
  electron.clipboard.readText = () => DNA;

  const monitorModule = require('../electron/windows-game-monitor.cjs');
  const { WindowsGameMonitor, createWindowsApi, handleKey, readWindow } = monitorModule;
  const api = createWindowsApi(require('koffi'));
  let gameWindow = null;
  let monitor = null;
  monitorModule.WindowsGameMonitor = class extends WindowsGameMonitor {
    constructor(options) {
      /* A stand-in counts as the game in front without taking the user's focus. */
      super(RUNNING_CK3 ? { ...options, api } : { ...options, api: { ...api, getForegroundWindow: () => gameWindow }, targetExecutable: path.basename(process.execPath) });
      monitor = this;
    }
  };
  const userWindow = api.getForegroundWindow();
  if (RUNNING_CK3) giveFocusBack = () => { if (userWindow) api.setForegroundWindow(userWindow); };
  require('../electron/main.cjs');
  await app.whenReady();
  const page = (name) => waitFor(name, () => BrowserWindow.getAllWindows().find((window) => window.webContents.getURL().endsWith(name)));
  const gallery = await page('/renderer/index.html');
  await waitFor('the gallery', () => gallery.webContents.executeJavaScript("typeof state === 'object' && state.galleries.length > 0").catch(() => false));

  checkMeasurement();
  const failures = [];
  let titleBar = false;
  let recordedTitleBar = false;
  const measure = async (label, handle, expectTitleBar = null) => {
    gameWindow = handle;
    const { bounds, clientBounds } = await waitFor(`${label} in front`, () => {
      const game = monitor.refresh();
      return game?.hwnd === handleKey(handle) && game;
    }, RUNNING_CK3 ? 30_000 : 15_000);
    titleBar = bounds.height > clientBounds.height;
    const dock = await page('/electron/game-dock.html');
    /* Window sizes are whole units, so a scaled display can miss the picture by a few pixels. */
    await waitFor(`the dock over ${label}`, async () => dock.isVisible() && dock.webContents.executeJavaScript(`dockState.mode === 'compact' && Math.abs(innerWidth * devicePixelRatio - ${clientBounds.width}) < 4`));
    for (const [name, crop] of Object.entries(FRAMES)) {
      const result = await framePortrait({ dock, gallery, archive, crop });
      const quarters = result.quarters.map(({ x, y, difference, elsewhere }) => `${x},${y} (match ${difference.toFixed(1)}, elsewhere ${elsewhere.toFixed(1)})`).join(', ');
      const withTitleBar = recordedWithTitleBar(result.video, { bounds, clientBounds });
      recordedTitleBar = withTitleBar;
      const recorded = titleBar ? ` ${withTitleBar ? 'with' : 'without'} title bar` : '';
      console.log(`${label}, ${name}: window ${bounds.width}x${bounds.height}, picture ${clientBounds.width}x${clientBounds.height}, video ${result.video.width}x${result.video.height}${recorded}, frame ${Math.round(result.frame.size)} px; portrait off by ${result.pixels} px. Quarters: ${quarters}`);
      if (expectTitleBar !== null && withTitleBar !== expectTitleBar) failures.push(`${label}, ${name}: recorded${recorded}, so this run did not check what it is for`);
      if (!result.clear) failures.push(`${label}, ${name}: the picture is too plain to compare`);
      else if (result.pixels > result.limit) failures.push(`${label}, ${name}: ${result.pixels} px`);
    }
  };

  if (RUNNING_CK3) {
    const sources = await electron.desktopCapturer.getSources({ types: ['window'], thumbnailSize: { width: 0, height: 0 } });
    const handle = sources.filter((source) => /crusader kings iii/i.test(source.name)).map((source) => BigInt(source.id.split(':')[1])).find((candidate) => readWindow(api, candidate)?.executable === 'ck3.exe');
    assert.ok(handle, 'CK3 is not running.');
    api.setForegroundWindow(handle);
    await delay(300);
    /* Windows refuses this to a background program while someone is using the computer. */
    if (handleKey(api.getForegroundWindow()) !== handleKey(handle)) console.log('Windows kept another program in front. Click the CK3 window within 30 seconds to start the measurement.');
    try { await measure('CK3', handle); }
    finally { giveFocusBack(); }
  } else {
    const other = openStandInOfAnotherProgram(scratch);
    try { await measure("another program's window", await other.handle, true); }
    finally { other.child.kill(); }
    const own = await openStandIn();
    await measure("the app's own window", windowHandle(own), false);
  }
  assert.deepEqual(failures, [], 'A saved portrait is not the part of the game that was framed.');
  if (!RUNNING_CK3) console.log('Dock framing check passed: windows with a title bar, recorded with it and without it.');
  else if (titleBar) console.log(`Dock framing check passed: CK3 in a window, recorded ${recordedTitleBar ? 'with' : 'without'} its title bar.`);
  else console.log('Dock framing check passed for CK3 without a title bar. Switch CK3 to windowed mode to check that case too.');
}

if (!electron.app) runInElectron();
else if (process.env.CK3_FRAMING_STAND_IN) {
  electron.app.setPath('userData', process.env.CK3_FRAMING_STAND_IN);
  electron.app.whenReady().then(openStandIn).then((window) => { console.log(`WINDOW ${windowHandle(window)}`); }).catch((error) => { console.error(error); electron.app.exit(1); });
  setTimeout(() => electron.app.exit(0), 60_000);
} else {
  electron.app.setPath('userData', path.join(process.env.CK3_FRAMING_SCRATCH || os.tmpdir(), 'profile'));
  setTimeout(() => { giveFocusBack(); console.error('Dock framing check timed out.'); electron.app.exit(1); }, TIME_LIMIT_MS);
  main().then(() => electron.app.exit(0)).catch((error) => { console.error(error); electron.app.exit(1); });
}
