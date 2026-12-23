const { contextBridge, ipcRenderer } = require('electron');

const COMMAND_TIMEOUT_MS = 25_000;
/* These commands may first have to search all of CK3's memory. The service ends them at its
   own limits. Reporting a failure sooner would offer another attempt while the first one
   can still write DNA, so this is only a fallback for a service that never answers. */
const LIVE_COMMAND_TIMEOUT_MS = 300_000;
const LIVE_COMMANDS = new Set(['live-import', 'live-prepare-apply', 'live-undo', 'live-retry']);

const pending = new Map();
let operationCounter = 0;

ipcRenderer.on('game-dock:result', (_event, result) => {
  const request = pending.get(result?.operationId);
  if (!request) return;
  pending.delete(result.operationId);
  clearTimeout(request.timeout);
  request.resolve(result);
});

contextBridge.exposeInMainWorld('gameDock', {
  ready: () => ipcRenderer.send('game-dock:ready'),
  command(type, payload = {}) {
    const operationId = `${Date.now().toString(36)}-${(++operationCounter).toString(36)}`;
    return new Promise((resolve) => {
      const timeout = setTimeout(() => {
        pending.delete(operationId);
        resolve({ ok: false, error: 'The gallery did not respond. Try again.' });
      }, LIVE_COMMANDS.has(type) ? LIVE_COMMAND_TIMEOUT_MS : COMMAND_TIMEOUT_MS);
      pending.set(operationId, { resolve, timeout });
      ipcRenderer.send('game-dock:command', { operationId, type, payload });
    });
  },
  setInteractive: (interactive) => ipcRenderer.send('game-dock:interactive', Boolean(interactive)),
  setHover: (hovered) => ipcRenderer.send('game-dock:hover', Boolean(hovered)),
  setHitRegions: (regions) => ipcRenderer.send('game-dock:hit-regions', regions),
  setTextInput: (active) => ipcRenderer.send('game-dock:text-input', Boolean(active)),
  onState: (callback) => {
    if (typeof callback !== 'function') return () => {};
    const listener = (_event, state) => callback(state);
    ipcRenderer.on('game-dock:state', listener);
    return () => ipcRenderer.removeListener('game-dock:state', listener);
  },
});
