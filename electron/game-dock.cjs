const { WindowsCursorGuard, DOCK_CURSOR_INSET } = require('./windows-cursor-guard.cjs');
const { MAX_COLLECTION_NAME_LENGTH } = require('./game-dock-commands.cjs');
const { dockSurfacePlacement } = require('./game-dock-geometry.js');

const DOCK_POSITIONS = new Set(['left', 'center', 'right']);
const DOCK_RESTING_HEIGHT = 6;
const DOCK_COMPACT_HEIGHT = 48;
const DOCK_EXPANDED_HEIGHT = 310;

function normalizeLiveLinkPreferences(preferences = {}) {
  const decision = ['undecided', 'enabled', 'declined'].includes(preferences?.liveLink?.decision) ? preferences.liveLink.decision : 'undecided';
  return { decision, enabled: decision === 'enabled' && preferences?.liveLink?.enabled === true };
}

function normalizeDockPreferences(preferences = {}) {
  return {
    enabled: typeof preferences.enabled === 'boolean' ? preferences.enabled : true,
    position: DOCK_POSITIONS.has(preferences.position) ? preferences.position : 'center',
    collection: typeof preferences.collection === 'string' ? preferences.collection.trim().slice(0, MAX_COLLECTION_NAME_LENGTH) : '',
    liveLink: normalizeLiveLinkPreferences(preferences),
  };
}

function gameDockBounds(game) {
  const bounds = game?.clientBounds || game?.bounds;
  if (![bounds?.x, bounds?.y, bounds?.width, bounds?.height].every(Number.isFinite) || bounds.width <= 0 || bounds.height <= 0) return null;
  return { x: Math.round(bounds.x), y: Math.round(bounds.y), width: Math.round(bounds.width), height: Math.round(bounds.height) };
}

/* Where CK3's own picture sits inside its window, in physical pixels. The dock covers only
   that picture, while a captured video can also contain the title bar and borders. */
function gameClientArea(game) {
  const frame = game?.bounds;
  const client = game?.clientBounds;
  if (![frame?.x, frame?.y, frame?.width, frame?.height, client?.x, client?.y, client?.width, client?.height].every(Number.isFinite)) return null;
  const left = Math.max(0, client.x - frame.x);
  const top = Math.max(0, client.y - frame.y);
  const right = Math.min(frame.width, client.x + client.width - frame.x);
  const bottom = Math.min(frame.height, client.y + client.height - frame.y);
  if (right <= left || bottom <= top) return null;
  return { x: left, y: top, width: right - left, height: bottom - top, frameWidth: frame.width, frameHeight: frame.height };
}

function gameDockWindowBounds(game, screen) {
  const physical = gameDockBounds(game);
  if (!physical || typeof screen?.screenToDipRect !== 'function') return physical;
  const bounds = screen.screenToDipRect(null, physical);
  return { x: Math.round(bounds.x), y: Math.round(bounds.y), width: Math.round(bounds.width), height: Math.round(bounds.height) };
}

function shouldShowDock(game, enabled, editing, focused) {
  return Boolean(enabled && (game || (editing && focused)));
}

function dockSurfaceBounds(gameBounds, mode = 'compact', position = 'center', revealed = false) {
  if (!gameBounds) return null;
  const resting = mode === 'compact' && !revealed;
  /* Horizontal placement is shared with the renderer's hit regions and hover
     strip; only the heights intentionally differ per surface. */
  const placement = dockSurfacePlacement(gameBounds.width, mode, position, revealed);
  const height = resting ? DOCK_RESTING_HEIGHT : mode === 'compact' ? DOCK_COMPACT_HEIGHT : Math.min(DOCK_EXPANDED_HEIGHT, Math.max(160, gameBounds.height - 24));
  return { x: Math.round(gameBounds.x + placement.x), y: Math.round(gameBounds.y), width: placement.width, height };
}

class GameDock {
  constructor(options) {
    this.BrowserWindow = options.BrowserWindow;
    this.screen = options.screen;
    this.monitor = options.monitor;
    this.htmlPath = options.htmlPath;
    this.preloadPath = options.preloadPath;
    this.onCommand = options.onCommand || (() => ({ ok: false, error: 'The gallery is not ready.' }));
    this.onPreferencesChange = options.onPreferencesChange || (() => {});
    this.onDraftVisibilityChange = options.onDraftVisibilityChange || (() => {});
    this.onGameLoss = options.onGameLoss || (() => {});
    this.logger = options.logger || console;
    this.cursorGuard = options.cursorGuard || new WindowsCursorGuard({ logger: this.logger });
    this.cursorHoverRequested = false;
    this.preferences = normalizeDockPreferences(options.preferences);
    this.window = null;
    this.ready = false;
    this.editing = false;
    this.editingGame = null;
    this.nativeHitTesting = false;
    this.hitRegions = [];
    this.cursorHitRegions = [];
    this.focusReturnHwnd = '';
    this.game = null;
    this.started = false;
    this.destroyed = false;
    this.lastDraftVisible = false;
    this.state = {
      mode: 'compact',
      visible: false,
      connected: false,
      busy: false,
      collections: [],
      collection: this.preferences.collection,
      position: this.preferences.position,
      draftId: null,
      characterId: null,
      characterName: '',
      dnaReady: false,
      quickAddReady: false,
      dnaAttached: false,
      message: '',
      error: '',
      capture: null,
      crop: null,
      sourceSize: null,
      shortcut: 'CommandOrControl+Alt+G',
      loopSearchSeconds: 2,
      undoUntil: 0,
      sound: true,
      liveEnabled: this.preferences.liveLink.enabled,
      liveSelectedName: '',
      liveCanApply: false,
      liveApplySource: '',
      liveClipboardFormat: '',
      liveTargetAvailable: false,
      liveDetectedName: '',
      liveTargetName: '',
      liveUndoUntil: 0,
      liveApplyId: '',
      liveRetry: false,
      liveImported: false,
      commandEpoch: 0,
    };
    this.handleGameChange = (game) => this.setGame(game);
    this.reposition = () => this.positionWindow();
    this.handleBlur = () => {
      this.releaseCursorGuard();
      if (!this.editing) return;
      const draftId = this.state.draftId;
      const editingGame = this.editingGame;
      const game = this.game;
      this.editing = false;
      this.editingGame = null;
      this.focusReturnHwnd = '';
      this.window?.setFocusable(false);
      this.refreshVisibility();
      /* If Windows already reported another foreground app, this blur is a real
         departure rather than the dock taking focus for text input. */
      if (!game) this.onGameLoss(draftId, editingGame, null);
    };
  }

  start() {
    if (this.started) return true;
    if (!this.preferences.enabled || this.destroyed) return false;
    this.started = true;
    this.monitor.on('change', this.handleGameChange);
    ['display-added', 'display-removed', 'display-metrics-changed'].forEach((name) => this.screen.on?.(name, this.reposition));
    if (!this.monitor.start()) {
      this.stopListeners();
      return false;
    }
    this.setGame(this.monitor.state);
    return true;
  }

  stopListeners() {
    this.monitor.removeListener('change', this.handleGameChange);
    ['display-added', 'display-removed', 'display-metrics-changed'].forEach((name) => this.screen.removeListener?.(name, this.reposition));
    this.started = false;
  }

  setEnabled(enabled) {
    this.setPreferences({ enabled });
    if (!enabled) {
      this.hide();
      this.monitor.stop();
      this.stopListeners();
      this.setGame(null);
      return false;
    }
    if (!this.destroyed) this.start();
    return this.started;
  }

  syncPreferences(preferences) {
    this.preferences = normalizeDockPreferences({ ...this.preferences, ...preferences });
  }

  setPreferences(preferences) {
    this.syncPreferences(preferences);
    this.update({ position: this.preferences.position });
    if (this.preferences.collection) this.update({ collection: this.preferences.collection });
    this.onPreferencesChange({ ...this.preferences });
  }

  setLibrary(galleries, collection = this.state.collection) {
    const collections = Array.isArray(galleries) ? galleries.map((gallery) => typeof gallery === 'string' ? gallery : gallery?.name).filter((name) => typeof name === 'string' && name.trim()).slice(0, 1000) : [];
    const selected = collections.includes(collection) ? collection : collections.includes(this.preferences.collection) ? this.preferences.collection : collections[0] || '';
    this.update({ collections, collection: selected });
    return selected;
  }

  setGame(game) {
    const previous = this.game;
    /* Text input deliberately makes the dock foreground. Defer workflow cancellation
       until its blur proves the user actually left the editing surface. */
    if (previous && game && previous.hwnd !== game.hwnd) this.releaseCursorGuard();
    this.game = game || null;
    if (!this.editing && previous && (!game || previous.hwnd !== game.hwnd)) this.onGameLoss(this.state.draftId, previous, game || null);
    this.refreshVisibility();
  }

  refreshVisibility() {
    const visible = shouldShowDock(this.game, this.preferences.enabled, this.editing, Boolean(this.window?.isFocused()));
    this.state.connected = Boolean(this.game);
    this.state.visible = visible;
    if (visible) {
      this.ensureWindow();
      this.positionWindow();
      this.startCursorGuard();
      this.window?.showInactive();
      this.present();
    } else this.hide();
    this.syncDraftVisibility();
  }

  syncDraftVisibility() {
    const active = Boolean(this.state.visible && this.state.mode === 'draft' && !this.state.dnaReady);
    if (active === this.lastDraftVisible) return;
    this.lastDraftVisible = active;
    this.onDraftVisibilityChange(active);
  }

  positionWindow() {
    if (!this.window || this.window.isDestroyed()) return;
    const bounds = gameDockWindowBounds(this.game, this.screen);
    if (!bounds) return;
    /* ClipCursor uses physical pixels while BrowserWindow bounds are DIPs. Re-arm
       after a real game/display move, not a transient focus-only game loss. */
    const current = this.window.getBounds();
    const moved = ['x', 'y', 'width', 'height'].some((key) => current[key] !== bounds[key]);
    if (moved && this.cursorGuard.active) this.cursorGuard.release();
    this.window.setBounds(bounds, false);
    if (this.nativeHitTesting) {
      const regions = this.hitRegions.length
        ? this.hitRegions.map((region) => ({ ...region, cursor: this.cursorHitRegions.includes(region) }))
        : this.initialHitRegions();
      this.applyHitRegions(regions);
    }
    this.present();
  }

  initialHitRegions() {
    const gameBounds = this.window?.getBounds();
    if (!gameBounds) return [{ x: 0, y: 0, width: 1, height: 1 }];
    const resting = dockSurfaceBounds(gameBounds, 'compact', this.state.position, false);
    /* The extra two rows let ClipCursor land at y=6 without leaving the resting
       native shape. Only the visible 280 px strip can activate the dock. */
    return [{ x: resting.x - gameBounds.x, y: resting.y - gameBounds.y, width: resting.width, height: DOCK_CURSOR_INSET + 2 }];
  }

  releaseCursorGuard() {
    this.cursorHoverRequested = false;
    this.cursorGuard.release();
  }

  startCursorGuard() {
    if (!this.nativeHitTesting || this.destroyed || !this.state.visible || !this.window || this.window.isDestroyed()) return false;
    if (typeof this.cursorGuard.start !== 'function') return false;
    return this.cursorGuard.start((point) => this.handleNativeCursorMove(point));
  }

  handleNativeCursorMove(point) {
    if (this.destroyed || !this.game || !this.state.visible || !this.window || this.window.isDestroyed()) return false;
    const dipPoint = this.screen.screenToDipPoint?.(point) || point;
    const bounds = this.window.getBounds();
    const x = dipPoint.x - bounds.x;
    const y = dipPoint.y - bounds.y;
    const inside = this.cursorHitRegions.some((region) => x >= region.x && x < region.x + region.width && y >= region.y && y < region.y + region.height);
    if (!inside) {
      if (this.cursorGuard.active || this.cursorHoverRequested) this.releaseCursorGuard();
      return false;
    }
    /* This runs before Chromium's hover IPC. A fast entry is clipped on its first
       native mouse message, while points outside the current shape stay in CK3. */
    return this.setCursorHover(true);
  }

  setCursorHover(hovered) {
    this.cursorHoverRequested = Boolean(hovered && this.game && this.state.visible && !this.destroyed);
    if (!this.cursorHoverRequested) {
      this.cursorGuard.release();
      return false;
    }
    return this.armCursorGuard();
  }

  armCursorGuard() {
    if (this.cursorGuard.active) {
      this.cursorGuard.check?.();
      return this.cursorGuard.active;
    }
    if (!this.cursorHoverRequested || this.destroyed || !this.state.visible || !this.window || this.window.isDestroyed()) return false;
    const gameBounds = gameDockBounds(this.game);
    if (!gameBounds) return false;
    /* Resting native hit regions extend two rows below the visual strip so the
       clamped pointer remains inside before the expansion IPC reaches Windows. */
    const landingInsideDock = this.cursorHitRegions.some((region) => region.y <= DOCK_CURSOR_INSET && region.y + region.height > DOCK_CURSOR_INSET);
    if (!landingInsideDock) return false;
    return this.cursorGuard.arm(gameBounds, (point) => {
      if (!this.cursorHoverRequested || !this.window || this.window.isDestroyed()) return false;
      const dipPoint = this.screen.screenToDipPoint?.(point) || point;
      const bounds = this.window.getBounds();
      const x = dipPoint.x - bounds.x;
      const y = dipPoint.y - bounds.y;
      /* Keep the renderer's hover request across a native watchdog exit. If a DOM
         leave was missed, the next shape publication rechecks the physical pointer
         and can re-arm on re-entry; a stale request alone never engages clipping. */
      return this.cursorHitRegions.some((region) => x >= region.x && x < region.x + region.width && y >= region.y && y < region.y + region.height);
    });
  }

  applyHitRegions(regions) {
    if (!this.nativeHitTesting || !this.window || this.window.isDestroyed()) return false;
    const bounds = this.window.getBounds();
    const normalized = [];
    const cursorRegions = [];
    for (const region of Array.isArray(regions) ? regions.slice(0, 8) : []) {
      if (![region?.x, region?.y, region?.width, region?.height].every(Number.isFinite)) continue;
      const left = Math.max(0, Math.floor(region.x));
      const top = Math.max(0, Math.floor(region.y));
      const right = Math.min(bounds.width, Math.ceil(region.x + region.width));
      const bottom = Math.min(bounds.height, Math.ceil(region.y + region.height));
      if (right <= left || bottom <= top) continue;
      const normalizedRegion = { x: left, y: top, width: right - left, height: bottom - top };
      normalized.push(normalizedRegion);
      if (region.cursor !== false) cursorRegions.push(normalizedRegion);
    }
    this.hitRegions = normalized;
    this.cursorHitRegions = cursorRegions;
    /* An empty set resets Electron's shape to the entire transparent game window.
       Keep a one-pixel inert region instead while the next renderer state arrives. */
    this.window.setShape(normalized.length ? normalized : [{ x: 0, y: 0, width: 1, height: 1 }]);
    this.armCursorGuard();
    return true;
  }

  ensureWindow() {
    if (this.window && !this.window.isDestroyed()) return;
    this.ready = false;
    const initialBounds = gameDockWindowBounds(this.game, this.screen);
    const window = new this.BrowserWindow({
      width: initialBounds?.width || 800,
      height: initialBounds?.height || 100,
      show: false,
      frame: false,
      transparent: true,
      resizable: false,
      movable: false,
      minimizable: false,
      maximizable: false,
      fullscreenable: false,
      focusable: false,
      skipTaskbar: true,
      alwaysOnTop: true,
      hasShadow: false,
      backgroundColor: '#00000000',
      title: 'Bloodline CK3 game dock',
      webPreferences: {
        preload: this.preloadPath,
        contextIsolation: true,
        sandbox: true,
        nodeIntegration: false,
        partition: 'game-dock',
        devTools: false,
        backgroundThrottling: false,
        spellcheck: false,
      },
    });
    this.window = window;
    /* Windows native shapes make only the actual dock and crop controls clickable.
       Unlike whole-window setIgnoreMouseEvents toggles, they remain correct after a
       synthetic mouseleave, a DOM replacement, or a pointer that never moves again. */
    this.nativeHitTesting = process.platform === 'win32' && typeof window.setShape === 'function';
    window.setIgnoreMouseEvents(!this.nativeHitTesting, { forward: !this.nativeHitTesting });
    if (this.nativeHitTesting) this.applyHitRegions(this.initialHitRegions());
    window.setContentProtection(true);
    window.setAlwaysOnTop(true, 'screen-saver');
    window.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
    window.webContents.on('will-navigate', (event) => event.preventDefault());
    window.webContents.on('ipc-message', (event, channel, payload) => {
      if (this.window !== window || event?.senderFrame !== event.sender?.mainFrame) return;
      if (channel === 'game-dock:ready') {
        this.ready = true;
        this.present();
      } else if (channel === 'game-dock:interactive') {
        if (!this.nativeHitTesting && !this.destroyed) window.setIgnoreMouseEvents(!payload, { forward: true });
      } else if (channel === 'game-dock:hover') {
        this.setCursorHover(Boolean(payload));
      } else if (channel === 'game-dock:hit-regions') {
        this.applyHitRegions(payload);
      } else if (channel === 'game-dock:text-input') {
        this.setTextInput(Boolean(payload));
      } else if (channel === 'game-dock:command') {
        void this.receiveCommand(payload, event);
      }
    });
    window.webContents.on('preload-error', (_event, preloadPath, error) => {
      this.logger.error(`Game dock preload failed (${preloadPath}):`, error);
    });
    window.on('blur', this.handleBlur);
    window.on('closed', () => {
      if (this.window === window) {
        this.releaseCursorGuard();
        this.cursorGuard.stop?.();
        this.window = null;
        this.ready = false;
        this.editing = false;
      }
    });
    window.loadFile(this.htmlPath).catch((error) => this.logger.error('Game dock could not load:', error));
  }

  setTextInput(active) {
    if (!this.window || this.window.isDestroyed() || !this.state.visible) return false;
    if (active && !this.editing) this.editingGame = this.game;
    this.editing = active;
    if (active) {
      this.focusReturnHwnd = this.game?.hwnd || this.focusReturnHwnd;
      this.window.setFocusable(true);
      this.window.focus();
    } else {
      const editingGame = this.editingGame;
      this.editingGame = null;
      const focusReturnHwnd = this.focusReturnHwnd || this.game?.hwnd || '';
      this.focusReturnHwnd = '';
      this.window.setFocusable(false);
      this.window.showInactive();
      const restored = focusReturnHwnd ? this.monitor.restoreFocus(focusReturnHwnd) : false;
      /* The foreground confirmation arrives later via the monitor's out-of-context
         event. Until it lands, the game focus was just returned to remains the valid
         command context — otherwise every command from a dock text field races its
         own text-input IPC and can fail as if CK3 had lost its window. */
      if (!this.game && restored && editingGame && String(editingGame.hwnd) === String(focusReturnHwnd)) this.game = editingGame;
      this.refreshVisibility();
    }
    return true;
  }

  async receiveCommand(command, event) {
    const operationId = typeof command?.operationId === 'string' ? command.operationId.slice(0, 100) : '';
    let result;
    try {
      if (!operationId || typeof command?.type !== 'string' || !/^[a-z][a-z0-9-]{1,50}$/.test(command.type)) throw new Error('The dock command is invalid.');
      if (!event?.senderFrame || event.senderFrame !== event.sender?.mainFrame) throw new Error('The dock command sender is invalid.');
      result = await this.onCommand({ operationId, type: command.type, payload: command.payload || {} });
    } catch (error) {
      result = { ok: false, error: String(error.message || error).slice(0, 256) };
    }
    if (this.window && !this.window.isDestroyed()) this.window.webContents.send('game-dock:result', { operationId, ...(result || { ok: true }) });
  }

  update(patch) {
    Object.assign(this.state, patch || {});
    this.present();
    this.syncDraftVisibility();
  }

  retirePendingCommands() {
    this.state.commandEpoch = (Number(this.state.commandEpoch) || 0) + 1;
    this.present();
  }

  present() {
    if (!this.ready || !this.window || this.window.isDestroyed()) return;
    this.window.webContents.send('game-dock:state', { ...this.state, preferences: { ...this.preferences } });
  }

  hide() {
    this.releaseCursorGuard();
    this.cursorGuard.stop?.();
    this.editing = false;
    if (this.window && !this.window.isDestroyed()) {
      this.window.setFocusable(false);
      this.window.hide();
    }
    this.state.visible = false;
    /* A hidden native window may never deliver mouseleave/blur. Publish the hidden
       state so the renderer clears its deduplicated hover flag before the next show. */
    this.present();
    this.syncDraftVisibility();
  }

  destroy() {
    if (this.destroyed) return;
    this.destroyed = true;
    this.cursorHoverRequested = false;
    this.cursorGuard.destroy();
    this.stopListeners();
    this.monitor.stop();
    this.onDraftVisibilityChange(false);
    this.lastDraftVisible = false;
    if (this.window && !this.window.isDestroyed()) this.window.destroy();
    this.window = null;
    this.ready = false;
    this.editing = false;
    this.game = null;
    this.state.visible = false;
    this.state.connected = false;
  }
}

module.exports = {
  GameDock,
  dockSurfaceBounds,
  gameClientArea,
  gameDockBounds,
  gameDockWindowBounds,
  normalizeDockPreferences,
  shouldShowDock,
};
