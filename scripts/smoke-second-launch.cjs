const assert = require('node:assert/strict');
const { spawn, spawnSync } = require('node:child_process');
const fs = require('node:fs');
const fsPromises = require('node:fs/promises');
const os = require('node:os');
const path = require('node:path');
const { setTimeout: delay } = require('node:timers/promises');
const electron = require('electron');

/* Starts the app again while its gallery is open, and again while that gallery is closing. */
const projectRoot = path.join(__dirname, '..');
const scratch = process.env.CK3_SECOND_LAUNCH_SCRATCH;
/* The first gallery creates this list before it closes. Each one opened after that adds a line. */
const launchList = (directory) => path.join(directory, 'launches.txt');

async function waitFor(label, check, timeoutMs = 15_000) {
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    const value = await check();
    if (value) return value;
    if (Date.now() > deadline) throw new Error(`Timed out waiting for ${label}.`);
    await delay(50);
  }
}

/* A collection without characters would open as the sample gallery. */
function collections(name) {
  return JSON.stringify([{ name, characters: [{ id: 'character', name: 'Character', images: [], dna: '', tags: [], created: 1, modified: 1 }] }]);
}

function readJson(file) {
  try { return JSON.parse(fs.readFileSync(file, 'utf8')); }
  catch { return null; }
}

async function runInElectron() {
  /* The portable app deletes its folder when it ends, so a shared one would be emptied by
     the second launch while the first still runs from it. electron-builder documents false
     for a folder of its own, but only true has that effect. */
  assert.equal(require('../package.json').build.portable?.unpackDirName, true, 'Every portable launch needs a folder of its own.');
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), 'ck3-second-launch-'));
  /* Stands in for the portable file that the user started. Windows ignores the case of a file
     name, but a program reports its own as it was started. So the reopened gallery shows
     whether the app really started this file. */
  const portableFile = process.platform === 'win32' ? path.join(path.dirname(electron), path.basename(electron).toUpperCase()) : electron;
  const environment = { ...process.env, CK3_SECOND_LAUNCH_SCRATCH: directory, CK3_GALLERY_TEST_DATA_DIRECTORY: path.join(directory, 'archive'), PORTABLE_EXECUTABLE_FILE: portableFile };
  delete environment.ELECTRON_RUN_AS_NODE;
  try {
    const profile = `--user-data-dir=${path.join(directory, 'profile')}`;
    const result = spawnSync(electron, [__filename, profile], { stdio: 'inherit', env: environment });
    if (result.error) throw result.error;
    assert.equal(result.status, 0, 'The first gallery did not pass its checks.');
    const names = await waitFor('the gallery to open again', () => readJson(path.join(directory, 'reopened.json')), 30_000);
    assert.deepEqual(names, ['Saved while closing'], 'The reopened gallery must show the last save of the one that closed.');
    const launches = fs.readFileSync(launchList(directory), 'utf8').trim().split('\n').map((line) => JSON.parse(line));
    assert.deepEqual(launches, [{ file: portableFile, args: [__filename, profile] }], 'Two launches during closing must reopen the gallery once, from the file the user started.');
    console.log('Second launch smoke test passed: one gallery per archive, the open window returns as it was, and a launch during closing opens after the last save.');
  } finally {
    /* The reopened gallery may still be ending. rmSync would not wait for it. */
    try { await fsPromises.rm(directory, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }); } catch {}
  }
}

function launchAgain() {
  const child = spawn(process.execPath, [projectRoot, `--user-data-dir=${electron.app.getPath('userData')}`], { stdio: 'ignore' });
  return new Promise((resolve, reject) => {
    const timeout = setTimeout(() => {
      if (process.platform === 'win32') spawnSync('taskkill', ['/pid', String(child.pid), '/T', '/F'], { stdio: 'ignore' });
      else child.kill();
      reject(new Error('A second gallery opened next to the first.'));
    }, 15_000);
    child.once('error', reject);
    child.once('exit', (code) => { clearTimeout(timeout); resolve(code); });
  });
}

async function openGallery() {
  require('../electron/main.cjs');
  await electron.app.whenReady();
  const gallery = await waitFor('the gallery window', () => electron.BrowserWindow.getAllWindows().find((window) => window.webContents.getURL().endsWith('/renderer/index.html')));
  await waitFor('the archive', () => gallery.webContents.executeJavaScript("typeof state === 'object' && state.libraryReady").catch(() => false));
  return gallery;
}

async function firstGallery() {
  const archive = process.env.CK3_GALLERY_TEST_DATA_DIRECTORY;
  const archiveFile = path.join(archive, 'galleries.json');
  fs.mkdirSync(archive, { recursive: true });
  fs.writeFileSync(archiveFile, collections('Court'));
  fs.writeFileSync(path.join(archive, 'ui-settings.json'), JSON.stringify({ enabled: false, liveLink: { decision: 'declined', enabled: false } }));
  const gallery = await openGallery();

  const archiveBefore = fs.readFileSync(archiveFile, 'utf8');
  let focused = 0;
  gallery.focus = () => { focused += 1; };
  gallery.maximize();
  await waitFor('the gallery to be maximized', () => gallery.isMaximized());
  gallery.minimize();
  await waitFor('the gallery to be minimized', () => gallery.isMinimized());
  assert.equal(await launchAgain(), 0, 'A second launch must end quietly.');
  await waitFor('the open gallery to come forward', () => !gallery.isMinimized() && focused);
  await waitFor('the open gallery to be maximized again', () => gallery.isMaximized(), 3_000);
  assert.equal(fs.readFileSync(archiveFile, 'utf8'), archiveBefore, 'A second launch must not touch the archive.');

  fs.writeFileSync(launchList(scratch), '');
  let finishSave = null;
  const { rename } = fsPromises;
  fsPromises.rename = async (...paths) => {
    await new Promise((resolve) => { finishSave = resolve; });
    return rename(...paths);
  };
  gallery.webContents.executeJavaScript(`void desktop.save(${collections('Saved while closing')})`).catch(() => {});
  await waitFor('the last save', () => finishSave);
  gallery.close();
  await waitFor('the gallery to close', () => gallery.isDestroyed());
  assert.deepEqual(await Promise.all([launchAgain(), launchAgain()]), [0, 0], 'A launch during closing must end quietly.');
  assert.equal(readJson(archiveFile)[0].name, 'Court', 'The last save was over before the app was launched again.');
  finishSave();
}

async function reopenedGallery() {
  const gallery = await openGallery();
  const names = await gallery.webContents.executeJavaScript('state.galleries.map((collection) => collection.name)');
  fs.writeFileSync(path.join(scratch, 'reopened.json'), JSON.stringify(names));
  electron.app.exit(0);
}

if (!electron.app) runInElectron().catch((error) => { console.error(error); process.exitCode = 1; });
else {
  setTimeout(() => { console.error('Second launch smoke test timed out.'); electron.app.exit(1); }, 60_000);
  const reopened = fs.existsSync(launchList(scratch));
  if (reopened) fs.appendFileSync(launchList(scratch), `${JSON.stringify({ file: process.execPath, args: process.argv.slice(1) })}\n`);
  const gallery = reopened ? reopenedGallery() : firstGallery();
  gallery.catch((error) => { console.error(error); electron.app.exit(1); });
}
