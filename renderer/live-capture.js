const LIVE_CAPTURE_COMMAND_LABEL = /mac/i.test(navigator.platform || '') ? 'Cmd' : 'Ctrl';
const LIVE_CAPTURE_SHORTCUTS = [
  ['CommandOrControl+Alt+G', `${LIVE_CAPTURE_COMMAND_LABEL} + Alt + G`],
  ['CommandOrControl+Shift+G', `${LIVE_CAPTURE_COMMAND_LABEL} + Shift + G`],
  ['CommandOrControl+Alt+R', `${LIVE_CAPTURE_COMMAND_LABEL} + Alt + R`],
  ['CommandOrControl+Shift+R', `${LIVE_CAPTURE_COMMAND_LABEL} + Shift + R`],
];
const LIVE_CAPTURE_CROP_STORAGE_KEY = 'ck3-live-capture-crops-v1';
const LIVE_CAPTURE_LOOP_SEARCH_STORAGE_KEY = 'ck3-live-capture-loop-search-seconds-v1';

function createLiveCaptureSession(character, galleryName, dock = null) {
  return {
    characterId: character.id, galleryName, sources: [], selectedSourceId: null, stream: null,
    phase: 'loading', frames: 0, encodedFrames: 0, droppedFrames: 0, timer: null,
    durationTimer: null, matchingTimer: null, sessionId: null, shortcut: LIVE_CAPTURE_SHORTCUTS[0][0],
    loopSearchSeconds: savedLiveCaptureLoopSearchSeconds(), loopSearchDurationMs: 0, loopDeadline: 0,
    crop: null, recordingCrop: null, canvas: null, outputCanvas: null, outputFrameRequest: null,
    previewResizeObserver: null, previewResizeListener: null, previewResources: null, encoder: null,
    loopProcessor: null, recordingError: null, drawMode: false,
    ...(dock ? { dock: true, dockDraftId: dock.draftId, gameHwnd: dock.gameHwnd } : {}),
  };
}

async function showLiveCaptureModal() {
  const character = getActiveCharacter();
  const gallery = getGallery();
  if (!character || !gallery || state.preview || state.captureSession) return;
  if (hasMaximumPortraits(character)) return showToast(`This character already has ${MAX_PORTRAIT_VARIANTS} portrait variants.`, 'info');
  state.captureSession = createLiveCaptureSession(character, gallery.name);
  const capture = state.captureSession;
  renderLiveCaptureModal();
  try {
    const sources = await desktop.listCaptureSources();
    if (state.captureSession !== capture) return;
    capture.sources = sources;
    capture.phase = sources.length ? 'select-source' : 'empty';
  } catch (error) {
    if (state.captureSession !== capture) return;
    capture.phase = 'error'; capture.error = readableError(error, 'CK3 windows could not be listed.');
  }
  renderLiveCaptureModal();
}

async function refreshLiveCaptureSources() {
  const capture = state.captureSession;
  if (!capture) return;
  capture.phase = 'loading'; renderLiveCaptureModal();
  try {
    const sources = await desktop.listCaptureSources();
    if (state.captureSession !== capture) return;
    capture.sources = sources;
    capture.phase = capture.sources.length ? 'select-source' : 'empty';
  } catch (error) {
    if (state.captureSession !== capture) return;
    capture.phase = 'error'; capture.error = readableError(error, 'CK3 windows could not be listed.');
  }
  renderLiveCaptureModal();
}

function liveCaptureShortcutLabel(shortcut) {
  return LIVE_CAPTURE_SHORTCUTS.find(([value]) => value === shortcut)?.[1] || shortcut;
}

function liveCaptureDuration(elapsedMs) {
  const seconds = Math.max(0, Math.floor(elapsedMs / 1000));
  return `${String(Math.floor(seconds / 60)).padStart(2, '0')}:${String(seconds % 60).padStart(2, '0')}`;
}

function savedLiveCaptureLoopSearchSeconds() {
  try {
    const stored = localStorage.getItem(LIVE_CAPTURE_LOOP_SEARCH_STORAGE_KEY);
    const seconds = normalizeLiveCaptureLoopSearchSeconds(stored);
    if (stored !== null && stored !== String(seconds)) {
      try { localStorage.setItem(LIVE_CAPTURE_LOOP_SEARCH_STORAGE_KEY, String(seconds)); } catch { /* Use the normalized value even when storage cannot be repaired. */ }
    }
    return seconds;
  }
  catch { return LIVE_CAPTURE_LOOP_SEARCH_SECONDS_DEFAULT; }
}

function setLiveCaptureLoopSearchSeconds(value) {
  const capture = state.captureSession;
  if (!capture || !['loading', 'select-source', 'empty', 'error', 'starting', 'ready'].includes(capture.phase)) return capture?.loopSearchSeconds ?? LIVE_CAPTURE_LOOP_SEARCH_SECONDS_DEFAULT;
  const seconds = normalizeLiveCaptureLoopSearchSeconds(value);
  capture.loopSearchSeconds = seconds;
  try { localStorage.setItem(LIVE_CAPTURE_LOOP_SEARCH_STORAGE_KEY, String(seconds)); } catch { /* Storage can be unavailable in hardened renderer sessions. */ }
  return seconds;
}

function liveCaptureRecordingStatus(capture) {
  const elapsed = capture.startedAt ? Math.min(LIVE_CAPTURE_MAX_DURATION_MS, performance.now() - capture.startedAt) : 0;
  const dropped = capture.droppedFrames ? ` · ${capture.droppedFrames} dropped` : '';
  return `Recording ${liveCaptureDuration(elapsed)} / ${liveCaptureDuration(LIVE_CAPTURE_MAX_DURATION_MS)} · ${capture.encodedFrames} frames${dropped}. Press ${liveCaptureShortcutLabel(capture.shortcut)} in CK3 to stop.`;
}

function liveCaptureMatchingStatus(capture) {
  const seconds = Math.max(0, (capture.loopSearchDurationMs ?? capture.loopSearchSeconds * 1_000) / 1_000);
  const displaySeconds = Math.ceil(seconds * 10) / 10;
  return `Finding a smooth loop... up to ${displaySeconds} second${displaySeconds === 1 ? '' : 's'}. Press ${liveCaptureShortcutLabel(capture.shortcut)} again to finish now.`;
}

function liveCaptureCharacter(capture) {
  return state.galleries.find((gallery) => gallery.name === capture?.galleryName)?.characters.find((character) => character.id === capture?.characterId) || null;
}

function reportLiveCaptureStatus(capture, status) {
  if (!capture?.sessionId || !desktop?.setCaptureStatus) return Promise.resolve(false);
  return desktop.setCaptureStatus(capture.sessionId, status).catch(() => false);
}

function liveCaptureNumberControl(input, target, label, disabled = '') {
  return `<span class="capture-number-control">${input}<span class="capture-number-buttons"><button type="button" class="capture-number-step-up" data-capture-number-step="1" data-capture-number-target="${target}" aria-label="Increase ${label}" title="Increase ${label}"${disabled}>${icon('chevron')}</button><button type="button" data-capture-number-step="-1" data-capture-number-target="${target}" aria-label="Decrease ${label}" title="Decrease ${label}"${disabled}>${icon('chevron')}</button></span></span>`;
}

function renderLiveCaptureModal() {
  const capture = state.captureSession;
  if (!capture) return;
  const sources = capture.sources.map((source) => `<button class="capture-source ${source.id === capture.selectedSourceId ? 'selected' : ''}" data-capture-source="${escapeHtml(source.id)}"><img src="${escapeHtml(source.thumbnail)}" alt=""/><span>${escapeHtml(source.name)}</span></button>`).join('');
  const shortcutOptions = LIVE_CAPTURE_SHORTCUTS.map(([value, label]) => `<option value="${value}"${capture.shortcut === value ? ' selected' : ''}>${label}</option>`).join('');
  const canFrame = capture.phase === 'ready';
  const shortcutLocked = !['loading', 'select-source', 'empty', 'error'].includes(capture.phase);
  const loopSearchLocked = !['loading', 'select-source', 'empty', 'error', 'starting', 'ready'].includes(capture.phase);
  const status = capture.phase === 'loading' ? 'Looking for an open Crusader Kings III window.'
    : capture.phase === 'empty' ? 'No visible Crusader Kings III window was found. Start CK3 in borderless or windowed mode, then refresh.'
      : capture.phase === 'error' ? capture.error
        : capture.phase === 'starting' ? 'Opening the selected CK3 window.'
        : capture.phase === 'starting-recording' ? 'Starting the high-quality video encoder.'
          : capture.phase === 'matching' ? liveCaptureMatchingStatus(capture)
          : capture.phase === 'finishing' ? 'Encoding and saving the live portrait.'
          : capture.phase === 'recording' ? liveCaptureRecordingStatus(capture)
          : capture.phase === 'ready' ? `Frame the portrait, then press ${liveCaptureShortcutLabel(capture.shortcut)} in CK3 to start recording.`
            : capture.error || 'Choose the visible Crusader Kings III window to capture.';
  const framingDisabled = canFrame ? '' : ' disabled';
  const precisionControls = `<details class="capture-precision"><summary>Precision controls</summary><div><div class="capture-precision-field"><label for="capture-coordinate-x">X</label>${liveCaptureNumberControl(`<input id="capture-coordinate-x" data-capture-coordinate="x" type="number" min="0" step="1"${framingDisabled}/>`, 'x', 'X', framingDisabled)}</div><div class="capture-precision-field"><label for="capture-coordinate-y">Y</label>${liveCaptureNumberControl(`<input id="capture-coordinate-y" data-capture-coordinate="y" type="number" min="0" step="1"${framingDisabled}/>`, 'y', 'Y', framingDisabled)}</div><div class="capture-precision-field"><label for="capture-coordinate-size">Size</label>${liveCaptureNumberControl(`<input id="capture-coordinate-size" data-capture-coordinate="size" type="number" min="1" step="1"${framingDisabled}/>`, 'size', 'size', framingDisabled)}</div><span>Arrow keys: 1 px · Shift: 10 px · +/-: resize</span></div></details>`;
  const preview = ['starting', 'ready', 'starting-recording', 'recording', 'matching', 'finishing', 'completing'].includes(capture.phase)
    ? `<div class="capture-workspace"><div><div class="capture-preview" id="capture-preview"><video id="capture-video" autoplay muted playsinline></video><div class="capture-selection" id="capture-selection" role="group" tabindex="0" aria-label="Portrait recording frame. Drag to move, use corner handles to resize, or use arrow keys to nudge."><div class="capture-selection-grid" aria-hidden="true"><span></span><span></span><span></span><span></span></div><span class="capture-handle north-west" data-capture-handle="north-west" aria-hidden="true"></span><span class="capture-handle north-east" data-capture-handle="north-east" aria-hidden="true"></span><span class="capture-handle south-east" data-capture-handle="south-east" aria-hidden="true"></span><span class="capture-handle south-west" data-capture-handle="south-west" aria-hidden="true"></span></div></div><div class="capture-frame-tools"><button class="outline-button" data-action="capture-draw" aria-pressed="false"${framingDisabled}>Draw new frame</button><button class="outline-button" data-action="capture-center"${framingDisabled}>Center</button><button class="outline-button" data-action="capture-reset"${framingDisabled}>Reset</button><span>Drag frame to move · corners to resize</span></div></div><aside class="capture-output-panel"><p class="eyebrow">RECORDED OUTPUT</p><canvas id="capture-output" width="450" height="450" role="img" aria-label="Live preview of the 450 by 450 recorded portrait"></canvas><span>450 × 450 WebM</span></aside></div>${precisionControls}`
    : `<div class="capture-sources">${sources || '<p class="variant-empty">No CK3 window available.</p>'}</div>`;
  const primary = capture.phase === 'empty' ? '<button class="outline-button" data-action="capture-refresh">Refresh</button>'
    : capture.phase === 'recording' ? '<button class="danger-button" data-action="capture-stop">Stop recording</button>'
      : capture.phase === 'matching' ? '<button class="danger-button" data-action="capture-stop">Finish now</button>' : '';
  state.modal = `<div class="modal-backdrop" ${modalPreserveAttribute('capture')}><div class="capture-modal" role="dialog" aria-modal="true" aria-labelledby="capture-title"><div class="modal-head"><div><p class="eyebrow">LIVE CK3 PORTRAIT</p><h2 id="capture-title">Capture ${escapeHtml(liveCaptureCharacter(capture)?.name || 'portrait')}</h2></div><button class="modal-close" data-action="close-modal" aria-label="Close live capture">${icon('close')}</button></div><p class="modal-copy">Capture the visible CK3 window. Keep it unobscured; borderless or windowed mode is recommended.</p><label class="capture-shortcut">Recording hotkey<select id="capture-shortcut"${shortcutLocked ? ' disabled' : ''}>${shortcutOptions}</select></label><div class="capture-shortcut"><label for="capture-loop-search-seconds">Smooth loop search</label><span class="capture-loop-search-control">${liveCaptureNumberControl(`<input id="capture-loop-search-seconds" type="number" min="1" max="${LIVE_CAPTURE_LOOP_SEARCH_SECONDS_MAX}" step="1" value="${capture.loopSearchSeconds}"${loopSearchLocked ? ' disabled' : ''} />`, 'capture-loop-search-seconds', 'smooth loop search', loopSearchLocked ? ' disabled' : '')}<span class="capture-loop-search-unit">seconds</span></span></div>${preview}<div class="capture-footer"><span id="capture-status" aria-live="polite">${escapeHtml(status)}</span><div><button class="outline-button" data-action="close-modal">Cancel</button>${primary}</div></div></div></div>`;
  render('modal');
  if (capture.stream) initializeLiveCapturePreview();
  if (typeof requestAnimationFrame === 'function') requestAnimationFrame(() => {
    const modal = document.querySelector('.capture-modal');
    if (state.captureSession !== capture || !modal || modal.contains(document.activeElement)) return;
    const target = capture.phase === 'ready' ? modal.querySelector('#capture-selection')
      : capture.phase === 'select-source' ? modal.querySelector('[data-capture-source]')
        : modal.querySelector('#capture-shortcut:not(:disabled), .modal-close');
    target?.focus({ preventScroll: true });
  });
}

function trapLiveCaptureFocus(event) {
  if (!state.captureSession || event.key !== 'Tab') return false;
  const modal = document.querySelector('.capture-modal');
  if (!modal) return false;
  const focusable = [...modal.querySelectorAll('button:not(:disabled), select:not(:disabled), input:not(:disabled), summary, [tabindex="0"]')]
    .filter((element) => element.getClientRects().length);
  if (!focusable.length) return false;
  const first = focusable[0];
  const last = focusable.at(-1);
  if (!modal.contains(document.activeElement) || (!event.shiftKey && document.activeElement === last) || (event.shiftKey && document.activeElement === first)) {
    event.preventDefault();
    (event.shiftKey ? last : first).focus();
    return true;
  }
  return false;
}

function dockCaptureStartupError(message, cancelled = false) {
  const error = new Error(message);
  if (cancelled) error.name = 'AbortError';
  return error;
}

function dockCaptureCancelled(capture) {
  return Boolean(capture?.dock && (capture.startupSignal?.aborted || state.captureSession !== capture));
}

function throwIfDockCaptureCancelled(capture) {
  if (dockCaptureCancelled(capture)) throw dockCaptureStartupError('Quick add was cancelled. Any saved character is kept.', true);
}

/* Chromium and Windows normally answer these steps quickly, but neither API guarantees
   settlement. Keep every startup wait cancellable and clean up a resource that arrives late. */
function waitForDockCaptureStep(value, capture, timeoutMessage, onLateValue = null) {
  if (!capture.dock) return Promise.resolve(value);
  try { throwIfDockCaptureCancelled(capture); } catch (error) { return Promise.reject(error); }
  const signal = capture.startupSignal;
  return new Promise((resolve, reject) => {
    let settled = false;
    const finish = (error, result) => {
      if (settled) return;
      settled = true;
      clearTimeout(timeout);
      signal?.removeEventListener('abort', aborted);
      error ? reject(error) : resolve(result);
    };
    const aborted = () => finish(dockCaptureStartupError('Quick add was cancelled. Any saved character is kept.', true));
    const deadline = Number.isFinite(capture.startupDeadline) ? capture.startupDeadline : Date.now() + 15_000;
    const remaining = Math.max(1, deadline - Date.now());
    const timeout = setTimeout(() => finish(dockCaptureStartupError(timeoutMessage)), remaining);
    signal?.addEventListener('abort', aborted, { once: true });
    Promise.resolve(value).then((result) => {
      if (settled || dockCaptureCancelled(capture)) onLateValue?.(result);
      else finish(null, result);
    }).catch((error) => finish(error));
  });
}

async function startDockLiveCapture(workflow, gameHwnd, { signal = null, timeoutMs = 15_000 } = {}) {
  const character = characterForPortraitTarget(workflow);
  if (!character) throw new Error('The new character no longer exists.');
  if (state.captureSession) throw dockBusyError();
  if (hasMaximumPortraits(character)) throw new Error(`This character already has ${MAX_PORTRAIT_VARIANTS} portrait variants.`);
  const capture = createLiveCaptureSession(character, workflow.galleryName, { draftId: workflow.draftId, gameHwnd });
  capture.startupSignal = signal;
  capture.startupDeadline = Date.now() + timeoutMs;
  state.captureSession = capture;
  const sources = await waitForDockCaptureStep(desktop.listCaptureSources(gameHwnd), capture, 'Windows did not provide the CK3 capture window in time.');
  if (!sources.length) throw new Error('The detected CK3 window cannot be captured. Use windowed or borderless mode and keep it visible.');
  capture.sources = sources;
  capture.phase = 'select-source';
  await selectLiveCaptureSource(sources[0].id);
  throwIfDockCaptureCancelled(capture);
  if (capture.error) throw new Error(capture.error);
}

/* Crops are kept in video pixels. The dock overlay covers only CK3's own picture, so a dock
   portrait is framed inside that part of the video. In windowed mode this leaves out the
   title bar and borders. The gallery's capture window shows and uses the whole video. */
function liveCaptureArea(capture, video) {
  return capture?.cropArea || { x: 0, y: 0, width: video.videoWidth, height: video.videoHeight };
}

function dockCaptureFraming(capture) {
  const area = liveCaptureArea(capture, capture.video);
  return {
    crop: capture.crop ? normalizedCaptureCrop(captureCropInArea(capture.crop, area), area.width, area.height) : null,
    sourceSize: { width: area.width, height: area.height },
  };
}

/* Keeps the same part of the game framed when the size of its picture changes. */
function fitDockCaptureCrop(capture) {
  const { videoWidth, videoHeight } = capture.video;
  const previous = capture.cropArea;
  const area = captureAreaInVideo(capture.gameArea, videoWidth, videoHeight);
  const saved = previous ? null : savedLiveCaptureCrop(videoWidth, videoHeight);
  const crop = previous && capture.crop
    ? restoredCaptureCrop(normalizedCaptureCrop(captureCropInArea(capture.crop, previous), previous.width, previous.height), area.width, area.height)
    : saved && clampCaptureCrop(captureCropInArea(saved, area), area.width, area.height);
  capture.cropArea = area;
  capture.crop = captureCropFromArea(crop || defaultCaptureCrop(area.width, area.height), area);
}

async function dockGameArea(capture) {
  try { return await desktop.captureGameArea?.(capture.sessionId) || null; }
  catch { return null; }
}

/* A title bar keeps its height, so it takes up a different share of a resized window. */
async function refreshDockGameArea(capture) {
  const gameArea = await dockGameArea(capture);
  if (!gameArea || state.captureSession !== capture || !['starting', 'ready'].includes(capture.phase)) return;
  const previous = capture.cropArea;
  capture.gameArea = gameArea;
  fitDockCaptureCrop(capture);
  const moved = ['x', 'y', 'width', 'height'].some((key) => capture.cropArea[key] !== previous?.[key]);
  if (moved && capture.phase === 'ready') void publishDockState(dockCaptureFraming(capture));
}

function initializeDockCaptureWorkspace(capture) {
  const workspace = document.createElement('div');
  workspace.setAttribute('aria-hidden', 'true');
  workspace.style.cssText = 'position:fixed;left:-10000px;top:0;width:16px;height:16px;opacity:0;pointer-events:none;overflow:hidden;';
  const video = document.createElement('video');
  video.autoplay = true;
  video.muted = true;
  video.playsInline = true;
  const output = document.createElement('canvas');
  output.width = 450;
  output.height = 450;
  workspace.append(video, output);
  document.body.append(workspace);
  capture.workspace = workspace;
  capture.video = video;
  capture.outputCanvas = output;
  capture.canvas = output;
  video.srcObject = capture.stream;
  const loadCrop = () => {
    if (video.videoWidth && video.videoHeight) fitDockCaptureCrop(capture);
  };
  if (video.videoWidth && video.videoHeight) loadCrop();
  else video.addEventListener('loadedmetadata', loadCrop, { once: true });
  const resizeListener = () => {
    if (!video.videoWidth || !video.videoHeight || state.captureSession !== capture) return;
    if (['starting-recording', 'recording', 'matching', 'finishing', 'completing'].includes(capture.phase)) {
      void cancelLiveCapture('CK3 capture resolution changed.');
      return;
    }
    fitDockCaptureCrop(capture);
    if (capture.phase === 'ready') void publishDockState(dockCaptureFraming(capture));
    void refreshDockGameArea(capture);
  };
  capture.previewResizeListener = resizeListener;
  video.addEventListener('resize', resizeListener);
}

async function selectLiveCaptureSource(sourceId) {
  const capture = state.captureSession;
  if (!capture || capture.phase !== 'select-source' || !capture.sources.some((source) => source.id === sourceId)) return;
  capture.phase = 'starting';
  capture.error = '';
  if (!capture.dock) renderLiveCaptureModal();
  let sessionId = null;
  let stream = null;
  try {
    const arming = desktop.armCapture(sourceId, capture.shortcut, capture.dock ? { dockDraftId: capture.dockDraftId, gameHwnd: capture.gameHwnd } : undefined);
    const armed = await waitForDockCaptureStep(arming, capture, 'The CK3 capture session did not respond.', (late) => {
      if (late?.sessionId) void desktop.releaseCapture(late.sessionId).catch(() => {});
    });
    sessionId = armed.sessionId;
    if (state.captureSession !== capture || capture.phase !== 'starting') {
      await desktop.releaseCapture(sessionId).catch(() => {});
      return;
    }
    throwIfDockCaptureCancelled(capture);
    capture.selectedSourceId = sourceId;
    capture.sessionId = sessionId;
    capture.shortcut = armed.shortcut;
    const display = navigator.mediaDevices.getDisplayMedia({ video: { frameRate: LIVE_CAPTURE_FPS }, audio: false });
    stream = await waitForDockCaptureStep(display, capture, 'Chromium did not start the CK3 capture stream in time.', (lateStream) => {
      lateStream?.getTracks().forEach((track) => track.stop());
    });
    if (state.captureSession !== capture || capture.phase !== 'starting') {
      stream.getTracks().forEach((track) => track.stop());
      await desktop.releaseCapture(sessionId).catch(() => {});
      return;
    }
    throwIfDockCaptureCancelled(capture);
    capture.stream = stream;
    stream.getVideoTracks()[0].addEventListener('ended', () => {
      if (state.captureSession === capture && ['starting', 'ready', 'starting-recording', 'recording', 'matching'].includes(capture.phase)) void cancelLiveCapture('CK3 window capture ended.');
    }, { once: true });
    if (capture.dock) {
      capture.gameArea = await waitForDockCaptureStep(dockGameArea(capture), capture, 'The CK3 capture session did not respond.');
      initializeDockCaptureWorkspace(capture);
    } else renderLiveCaptureModal();
    await waitForDockCaptureStep(waitForLiveCapturePreview(capture), capture, 'The CK3 capture preview timed out.');
    if (state.captureSession !== capture || capture.phase !== 'starting') {
      stream.getTracks().forEach((track) => track.stop());
      await desktop.releaseCapture(sessionId).catch(() => {});
      return;
    }
    throwIfDockCaptureCancelled(capture);
    capture.phase = 'ready';
    await waitForDockCaptureStep(reportLiveCaptureStatus(capture, { state: 'armed' }), capture, 'The CK3 capture status did not respond.');
    if (!capture.dock) renderLiveCaptureModal();
  } catch (error) {
    stream?.getTracks().forEach((track) => track.stop());
    const cancelled = capture.dock && (error?.name === 'AbortError' || dockCaptureCancelled(capture));
    const failure = readableError(error, 'CK3 capture could not start.');
    if (sessionId) await desktop.releaseCapture(sessionId, state.captureSession === capture && !cancelled ? failure : '').catch(() => {});
    if (state.captureSession !== capture) return;
    capture.sessionId = null;
    capture.phase = cancelled ? 'cancelled' : capture.dock ? 'error' : 'select-source';
    capture.error = cancelled ? '' : failure;
    if (!capture.dock) renderLiveCaptureModal();
  }
}

function waitForLiveCapturePreview(capture) {
  const video = capture?.dock ? capture.video : document.querySelector('#capture-video');
  if (!video) return Promise.reject(new Error('CK3 capture preview could not start.'));
  if (video.readyState >= HTMLMediaElement.HAVE_CURRENT_DATA) return Promise.resolve();
  return new Promise((resolve, reject) => {
    const timeout = setTimeout(() => reject(new Error('CK3 capture preview timed out.')), 5000);
    video.addEventListener('loadeddata', () => { clearTimeout(timeout); resolve(); }, { once: true });
    video.addEventListener('error', () => { clearTimeout(timeout); reject(new Error('CK3 capture preview could not be decoded.')); }, { once: true });
  });
}

function setLiveCaptureShortcut(shortcut) {
  const capture = state.captureSession;
  if (!capture || !['loading', 'select-source', 'empty', 'error'].includes(capture.phase) || !LIVE_CAPTURE_SHORTCUTS.some(([value]) => value === shortcut)) return;
  capture.shortcut = shortcut;
  capture.error = '';
  const status = document.querySelector('#capture-status');
  if (status && capture.phase === 'select-source') status.textContent = 'Choose the visible Crusader Kings III window to capture.';
}

function savedLiveCaptureCrop(videoWidth, videoHeight) {
  try {
    const parsed = JSON.parse(localStorage.getItem(LIVE_CAPTURE_CROP_STORAGE_KEY) || '{}');
    const crops = parsed && typeof parsed === 'object' && !Array.isArray(parsed) ? parsed : {};
    return restoredCaptureCrop(crops[`${videoWidth}x${videoHeight}`], videoWidth, videoHeight);
  } catch {
    try { localStorage.removeItem(LIVE_CAPTURE_CROP_STORAGE_KEY); } catch {}
    return null;
  }
}

function rememberLiveCaptureCrop(crop, videoWidth, videoHeight) {
  try {
    const parsed = JSON.parse(localStorage.getItem(LIVE_CAPTURE_CROP_STORAGE_KEY) || '{}');
    const crops = parsed && typeof parsed === 'object' && !Array.isArray(parsed) ? parsed : {};
    const key = `${videoWidth}x${videoHeight}`;
    crops[key] = normalizedCaptureCrop(crop, videoWidth, videoHeight);
    localStorage.setItem(LIVE_CAPTURE_CROP_STORAGE_KEY, JSON.stringify(crops));
  } catch {
    try {
      localStorage.removeItem(LIVE_CAPTURE_CROP_STORAGE_KEY);
      localStorage.setItem(LIVE_CAPTURE_CROP_STORAGE_KEY, JSON.stringify({
        [`${videoWidth}x${videoHeight}`]: normalizedCaptureCrop(crop, videoWidth, videoHeight),
      }));
    } catch { /* Storage can be unavailable in hardened renderer sessions. */ }
  }
}

function minimumLiveCaptureCrop(videoWidth) {
  return Math.max(32, Math.round(videoWidth / 40));
}

function liveCaptureVideo(capture = state.captureSession) {
  return capture?.video || document.querySelector('#capture-video');
}

function commitLiveCaptureCrop(nextCrop) {
  const capture = state.captureSession;
  const video = liveCaptureVideo(capture);
  if (!capture || capture.phase !== 'ready' || !video?.videoWidth || !video.videoHeight) return;
  const area = liveCaptureArea(capture, video);
  capture.crop = captureCropFromArea(clampCaptureCrop(captureCropInArea(nextCrop, area), area.width, area.height), area);
  capture.applyCrop?.();
  rememberLiveCaptureCrop(capture.crop, video.videoWidth, video.videoHeight);
}

function resetLiveCaptureCrop() {
  const capture = state.captureSession;
  const video = liveCaptureVideo(capture);
  if (!video?.videoWidth || !video.videoHeight) return;
  const area = liveCaptureArea(capture, video);
  commitLiveCaptureCrop(captureCropFromArea(defaultCaptureCrop(area.width, area.height), area));
}

function centerLiveCaptureCrop() {
  const capture = state.captureSession;
  const video = liveCaptureVideo(capture);
  if (capture?.crop && video?.videoWidth && video.videoHeight) commitLiveCaptureCrop(centeredCaptureCrop(capture.crop, video.videoWidth, video.videoHeight));
}

function updateDockCaptureCrop(normalized) {
  const capture = state.captureSession;
  const video = liveCaptureVideo(capture);
  if (!capture?.dock || capture.phase !== 'ready' || !video?.videoWidth || !video.videoHeight) throw new Error('The portrait frame is not ready to move.');
  const area = liveCaptureArea(capture, video);
  const crop = restoredCaptureCrop(normalized, area.width, area.height);
  if (!crop) throw new Error('The portrait frame is invalid.');
  commitLiveCaptureCrop(captureCropFromArea(crop, area));
  void publishDockState(dockCaptureFraming(capture));
}

function resetDockCaptureCrop() {
  const capture = state.captureSession;
  if (!capture?.dock || capture.phase !== 'ready') throw new Error('The portrait frame is not ready to reset.');
  resetLiveCaptureCrop();
  void publishDockState(dockCaptureFraming(capture));
}

function setLiveCaptureDrawMode(enabled) {
  const capture = state.captureSession;
  if (!capture || (enabled && capture.phase !== 'ready')) return;
  capture.drawMode = enabled;
  const preview = document.querySelector('#capture-preview');
  const button = document.querySelector('[data-action="capture-draw"]');
  preview?.classList.toggle('drawing', enabled);
  if (button) {
    button.setAttribute('aria-pressed', String(enabled));
    button.textContent = enabled ? 'Cancel drawing' : 'Draw new frame';
  }
}

function updateLiveCaptureCoordinate(field, value) {
  const capture = state.captureSession;
  const video = document.querySelector('#capture-video');
  if (!['x', 'y', 'size'].includes(field) || String(value).trim() === '') return capture?.crop?.[field] ?? null;
  const number = Number(value);
  if (!capture?.crop || capture.phase !== 'ready' || !video?.videoWidth || !video.videoHeight || !Number.isFinite(number)) return capture?.crop?.[field] ?? null;
  const nextCrop = { ...capture.crop, [field]: Math.round(number) };
  if (field === 'size') nextCrop.size = Math.max(minimumLiveCaptureCrop(video.videoWidth), nextCrop.size);
  commitLiveCaptureCrop(nextCrop);
  return capture.crop[field];
}

function initializeLiveCapturePreview() {
  const capture = state.captureSession;
  const video = document.querySelector('#capture-video');
  const preview = document.querySelector('#capture-preview');
  const selection = document.querySelector('#capture-selection');
  const output = document.querySelector('#capture-output');
  if (!capture || !video || !preview || !selection || !output || video.dataset.bound) return;
  cleanupLiveCapturePreview(capture);
  video.dataset.bound = 'true';
  video.srcObject = capture.stream;
  capture.video = video;
  capture.outputCanvas = output;
  const previewResources = { video, outputFrameRequest: null, resizeObserver: null, resizeListener: null };
  capture.previewResources = previewResources;
  const displayGeometry = () => {
    const videoRect = video.getBoundingClientRect();
    return { videoRect, display: displayRectForVideo(videoRect.width, videoRect.height, video.videoWidth, video.videoHeight) };
  };
  const apply = () => {
    if (!capture.crop || !video.videoWidth || !video.videoHeight) return;
    const { display } = displayGeometry();
    const selectionRect = selectionRectForCrop(capture.crop, display, video.videoWidth, video.videoHeight);
    selection.style.cssText = `width:${selectionRect.size}px;height:${selectionRect.size}px;left:${selectionRect.x}px;top:${selectionRect.y}px`;
    document.querySelectorAll('[data-capture-coordinate]').forEach((input) => {
      if (document.activeElement !== input) input.value = String(capture.crop[input.dataset.captureCoordinate]);
    });
  };
  capture.applyCrop = apply;
  const loadCrop = () => {
    if (!video.videoWidth || !video.videoHeight) return;
    capture.crop = capture.crop
      ? clampCaptureCrop(capture.crop, video.videoWidth, video.videoHeight)
      : savedLiveCaptureCrop(video.videoWidth, video.videoHeight) || defaultCaptureCrop(video.videoWidth, video.videoHeight);
    capture.sourceWidth = video.videoWidth;
    capture.sourceHeight = video.videoHeight;
    apply();
  };
  if (video.videoWidth && video.videoHeight) loadCrop();
  else video.addEventListener('loadedmetadata', loadCrop, { once: true });
  const resizeObserver = new ResizeObserver(apply);
  resizeObserver.observe(video);
  previewResources.resizeObserver = resizeObserver;
  capture.previewResizeObserver = resizeObserver;
  const resizeListener = () => {
    if (!video.videoWidth || !video.videoHeight) return;
    if (capture.phase === 'recording' || capture.phase === 'matching' || capture.phase === 'finishing' || capture.phase === 'completing') {
      void cancelLiveCapture('CK3 capture resolution changed.');
      return;
    }
    if (capture.crop && capture.sourceWidth && capture.sourceHeight) {
      const normalized = normalizedCaptureCrop(capture.crop, capture.sourceWidth, capture.sourceHeight);
      capture.crop = restoredCaptureCrop(normalized, video.videoWidth, video.videoHeight) || defaultCaptureCrop(video.videoWidth, video.videoHeight);
    }
    capture.sourceWidth = video.videoWidth;
    capture.sourceHeight = video.videoHeight;
    apply();
  };
  previewResources.resizeListener = resizeListener;
  capture.previewResizeListener = resizeListener;
  video.addEventListener('resize', resizeListener);

  const outputContext = output.getContext('2d');
  outputContext.imageSmoothingEnabled = true;
  outputContext.imageSmoothingQuality = 'high';
  let lastOutputPaint = 0;
  const paintOutput = (now) => {
    previewResources.outputFrameRequest = null;
    if (capture.previewResources === previewResources) capture.outputFrameRequest = null;
    if (!video.isConnected || state.captureSession !== capture) { cleanupLiveCapturePreview(capture, previewResources); return; }
    if (capture.crop && video.readyState >= HTMLMediaElement.HAVE_CURRENT_DATA && now - lastOutputPaint >= 1000 / LIVE_CAPTURE_FPS) {
      const crop = clampCaptureCrop(capture.crop, video.videoWidth, video.videoHeight);
      outputContext.drawImage(video, crop.x, crop.y, crop.size, crop.size, 0, 0, 450, 450);
      lastOutputPaint = now;
    }
    previewResources.outputFrameRequest = requestAnimationFrame(paintOutput);
    if (capture.previewResources === previewResources) capture.outputFrameRequest = previewResources.outputFrameRequest;
  };
  previewResources.outputFrameRequest = requestAnimationFrame(paintOutput);
  capture.outputFrameRequest = previewResources.outputFrameRequest;

  const displayPoint = (event) => {
    const { display, videoRect } = displayGeometry();
    return {
      display,
      point: { x: event.clientX - videoRect.left - display.x, y: event.clientY - videoRect.top - display.y },
    };
  };
  const sourcePoint = (event) => {
    const { display, point } = displayPoint(event);
    const scale = video.videoWidth / display.width;
    return { display, point, source: { x: point.x * scale, y: point.y * scale }, scale };
  };
  let drag = null;
  preview.addEventListener('pointerdown', (event) => {
    if (capture.phase !== 'ready') return;
    const { display, point, source } = sourcePoint(event);
    if (point.x < 0 || point.x > display.width || point.y < 0 || point.y > display.height) return;
    const handle = event.target.closest?.('[data-capture-handle]')?.dataset.captureHandle;
    const mode = capture.drawMode ? 'draw' : handle ? 'resize' : event.target.closest?.('#capture-selection') ? 'move' : null;
    if (!mode) return;
    drag = { mode, handle, crop: { ...capture.crop }, point, source };
    preview.setPointerCapture(event.pointerId);
    selection.focus({ preventScroll: true });
  });
  preview.addEventListener('pointermove', (event) => {
    if (!drag) return;
    if (capture.phase !== 'ready') { drag = null; return; }
    const { display, point, source, scale } = sourcePoint(event);
    let nextCrop = capture.crop;
    if (drag.mode === 'move') {
      nextCrop = moveCaptureCrop(drag.crop, source.x - drag.source.x, source.y - drag.source.y, video.videoWidth, video.videoHeight);
      if (!event.altKey) nextCrop = snapCaptureCrop(nextCrop, video.videoWidth, video.videoHeight, 7 * scale);
    }
    if (drag.mode === 'resize') nextCrop = resizeCaptureCrop(drag.crop, drag.handle, source, video.videoWidth, video.videoHeight, minimumLiveCaptureCrop(video.videoWidth));
    if (drag.mode === 'draw') {
      nextCrop = dragCaptureCrop(drag.point, point, display, video.videoWidth, video.videoHeight);
      if (nextCrop.size < minimumLiveCaptureCrop(video.videoWidth)) return;
    }
    capture.crop = nextCrop;
    apply();
  });
  const stopDragging = () => {
    if (!drag) return;
    drag = null;
    rememberLiveCaptureCrop(capture.crop, video.videoWidth, video.videoHeight);
    if (capture.drawMode) setLiveCaptureDrawMode(false);
  };
  preview.addEventListener('pointerup', stopDragging);
  preview.addEventListener('pointercancel', stopDragging);
  preview.addEventListener('lostpointercapture', stopDragging);
  selection.addEventListener('keydown', (event) => {
    if (capture.phase !== 'ready' || !capture.crop) return;
    const step = event.shiftKey ? 10 : 1;
    const movement = {
      ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step],
    }[event.key];
    let nextCrop = null;
    if (movement) nextCrop = moveCaptureCrop(capture.crop, movement[0], movement[1], video.videoWidth, video.videoHeight);
    if (['+', '='].includes(event.key)) nextCrop = resizeCaptureCropFromCenter(capture.crop, step * 2, video.videoWidth, video.videoHeight, minimumLiveCaptureCrop(video.videoWidth));
    if (['-', '_'].includes(event.key)) nextCrop = resizeCaptureCropFromCenter(capture.crop, step * -2, video.videoWidth, video.videoHeight, minimumLiveCaptureCrop(video.videoWidth));
    if (!nextCrop) return;
    event.preventDefault();
    capture.crop = nextCrop;
    apply();
    rememberLiveCaptureCrop(capture.crop, video.videoWidth, video.videoHeight);
  });
}

function paintDockCursorlessFrame(capture, frame) {
  if (!capture?.cursorlessCanvas || frame?.pixels?.byteLength !== 450 * 450 * 4) return false;
  const context = capture.cursorlessCanvas.getContext('2d');
  const image = context.createImageData(450, 450);
  image.data.set(new Uint8ClampedArray(frame.pixels));
  context.putImageData(image, 0, 0);
  capture.cursorlessFrameReady = true;
  return true;
}

function handleDockCursorlessFrame(capture, sessionId, frame, generation) {
  if (state.captureSession !== capture || capture.sessionId !== sessionId || capture.cursorlessGeneration !== generation) return;
  if (frame?.error) {
    capture.recordingError = new Error(String(frame.error).slice(0, 300));
    if (['starting-recording', 'recording', 'matching'].includes(capture.phase)) void cancelLiveCapture(readableError(capture.recordingError, 'Cursor-free CK3 capture ended.'));
    return;
  }
  paintDockCursorlessFrame(capture, frame);
}

async function stopDockCursorlessCapture(capture) {
  if (!capture) return false;
  capture.cursorlessGeneration = (capture.cursorlessGeneration || 0) + 1;
  capture.recordingCursorless = false;
  capture.cursorlessFrameReady = false;
  capture.cursorlessCanvas = null;
  const cleanup = capture.cursorlessFrameCleanup;
  capture.cursorlessFrameCleanup = null;
  try { cleanup?.(); } catch {}
  const shouldStop = capture.cursorlessCaptureActive;
  capture.cursorlessCaptureActive = false;
  if (shouldStop && capture.sessionId && typeof desktop?.stopCursorlessCapture === 'function') await desktop.stopCursorlessCapture(capture.sessionId).catch(() => false);
  return true;
}

async function startDockCursorlessCapture(capture) {
  if (!capture?.dock || !capture.recordingCrop || typeof desktop?.startCursorlessCapture !== 'function' || typeof desktop?.onCursorlessCaptureFrame !== 'function') throw new Error('Cursor-free CK3 capture is not ready.');
  await stopDockCursorlessCapture(capture);
  const generation = capture.cursorlessGeneration;
  const canvas = document.createElement('canvas');
  canvas.width = 450;
  canvas.height = 450;
  capture.cursorlessCanvas = canvas;
  capture.cursorlessCaptureActive = true;
  capture.cursorlessFrameCleanup = desktop.onCursorlessCaptureFrame((sessionId, frame) => handleDockCursorlessFrame(capture, sessionId, frame, generation));
  try {
    /* The worker draws CK3's window itself and never sees this video. A crop placed in the
       game's own picture means the same to both. */
    const area = liveCaptureArea(capture, capture.video);
    await desktop.startCursorlessCapture(capture.sessionId, captureCropInArea(capture.recordingCrop, area), { width: area.width, height: area.height });
    if (state.captureSession !== capture || capture.cursorlessGeneration !== generation || !capture.cursorlessCaptureActive) {
      const error = new Error('Cursor-free CK3 capture was cancelled.');
      error.name = 'AbortError';
      throw error;
    }
    capture.recordingCursorless = true;
  } catch (error) {
    await stopDockCursorlessCapture(capture);
    throw error;
  }
}

async function drawDockCursorlessSnapshot(capture) {
  const video = capture?.video;
  if (!capture?.dock || !video?.videoWidth || !video?.videoHeight || !capture.crop) return false;
  capture.recordingCrop = clampCaptureCrop(capture.crop, video.videoWidth, video.videoHeight);
  await startDockCursorlessCapture(capture);
  try {
    /* Copy the native cursor-free frame into the PNG canvas, then stop its 30 fps
       worker immediately; a snapshot must never fall back to the cursored video. */
    return drawLiveCaptureFrame(capture);
  } finally {
    await stopDockCursorlessCapture(capture);
  }
}

function drawLiveCaptureFrame(capture) {
  if (capture?.recordingCursorless) {
    if (!capture.cursorlessFrameReady || !capture.cursorlessCanvas || !capture.canvas) return false;
    capture.canvas.getContext('2d').drawImage(capture.cursorlessCanvas, 0, 0, 450, 450);
    return true;
  }
  const video = capture?.video || document.querySelector('#capture-video');
  const selectedCrop = capture?.recordingCrop || capture?.crop;
  if (!capture || !video || video.readyState < HTMLMediaElement.HAVE_CURRENT_DATA || !selectedCrop) return false;
  const context = capture.canvas.getContext('2d'); const crop = clampCaptureCrop(selectedCrop, video.videoWidth, video.videoHeight);
  context.imageSmoothingEnabled = true;
  context.imageSmoothingQuality = 'high';
  context.drawImage(video, crop.x, crop.y, crop.size, crop.size, 0, 0, 450, 450);
  return true;
}

function stopLiveCaptureOutputPreview(capture) {
  const frame = capture?.previewResources?.outputFrameRequest ?? capture?.outputFrameRequest;
  if (frame !== null && frame !== undefined) cancelAnimationFrame(frame);
  if (capture?.previewResources) capture.previewResources.outputFrameRequest = null;
  if (capture) capture.outputFrameRequest = null;
}

function cleanupLiveCapturePreview(capture, previewResources = capture?.previewResources) {
  if (!capture) return;
  if (!previewResources) {
    stopLiveCaptureOutputPreview(capture);
    capture.previewResizeObserver?.disconnect();
    capture.video?.removeEventListener?.('resize', capture.previewResizeListener);
    capture.previewResizeObserver = null;
    capture.previewResizeListener = null;
    return;
  }
  if (previewResources.outputFrameRequest !== null && previewResources.outputFrameRequest !== undefined) cancelAnimationFrame(previewResources.outputFrameRequest);
  previewResources.outputFrameRequest = null;
  previewResources.resizeObserver?.disconnect();
  previewResources.video?.removeEventListener?.('resize', previewResources.resizeListener);
  if (capture.previewResources !== previewResources) return;
  capture.previewResources = null;
  capture.outputFrameRequest = null;
  capture.previewResizeObserver = null;
  capture.previewResizeListener = null;
}

async function startLiveCaptureRecording(capture) {
  capture.canvas = capture.outputCanvas || document.querySelector('#capture-output') || document.createElement('canvas');
  capture.canvas.width = 450;
  capture.canvas.height = 450;
  capture.encoder = await createLiveCaptureEncoder({ bufferOnly: true });
  capture.loopProcessor = createLiveCaptureLoopProcessor({ encoder: capture.encoder });
  stopLiveCaptureOutputPreview(capture);
  capture.recordingError = null;
  const video = capture.video || document.querySelector('#capture-video');
  if (video?.videoWidth && video.videoHeight && capture.crop) capture.recordingCrop = clampCaptureCrop(capture.crop, video.videoWidth, video.videoHeight);
  if (capture.dock) await startDockCursorlessCapture(capture);
  if (!drawLiveCaptureFrame(capture)) {
    if (capture.dock) await stopDockCursorlessCapture(capture);
    capture.loopProcessor.close();
    capture.loopProcessor = null;
    capture.encoder.close();
    capture.encoder = null;
    throw new Error('Wait for the CK3 preview to finish loading before recording.');
  }
  capture.loopProcessor.push(capture.canvas, { sourceTimestamp: 0, captureTick: 0 });
  capture.frames = 1;
  capture.encodedFrames = 1;
  capture.droppedFrames = 0;
  capture.captureTicks = 1;
  capture.startedAt = performance.now();
  capture.lastTimestamp = 0;
  capture.lastStatusSecond = -1;
  capture.timer = setInterval(() => {
    capture.captureTicks += 1;
    if (capture.encoder.hasCapacity) {
      try {
        if (drawLiveCaptureFrame(capture)) {
          const elapsedTimestamp = Math.round((performance.now() - capture.startedAt) * 1_000);
          const timestamp = Math.max(elapsedTimestamp, capture.lastTimestamp + Math.round(1_000_000 / LIVE_CAPTURE_FPS));
          const decision = capture.loopProcessor.push(capture.canvas, { sourceTimestamp: timestamp, captureTick: capture.captureTicks });
          capture.lastTimestamp = timestamp;
          capture.encodedFrames += 1;
          capture.frames = capture.encodedFrames;
          if (decision) void completeLiveCaptureDecision(capture, decision);
          else if (capture.phase === 'matching' && capture.finishRequested && capture.loopProcessor.isReady) void completeLiveCaptureDecision(capture, 'fallback');
        } else capture.droppedFrames += 1;
      } catch (error) {
        capture.recordingError = error;
        if (state.captureSession === capture && ['recording', 'matching'].includes(capture.phase)) void cancelLiveCapture('WebM recording failed.');
        return;
      }
    } else capture.droppedFrames += 1;
    updateLiveCaptureRecordingStatus(capture);
    if (['recording', 'matching'].includes(capture.phase) && capture.captureTicks >= LIVE_CAPTURE_MAX_FRAMES) void completeLiveCaptureDecision(capture, 'fallback', 'Frame limit reached.');
  }, 1_000 / LIVE_CAPTURE_FPS);
}

async function stopLiveCaptureRecording(capture) {
  if (capture?.timer) clearInterval(capture.timer);
  if (capture?.durationTimer) clearTimeout(capture.durationTimer);
  if (capture?.matchingTimer) clearTimeout(capture.matchingTimer);
  if (capture) { capture.timer = null; capture.durationTimer = null; capture.matchingTimer = null; }
  if (capture?.dock) await stopDockCursorlessCapture(capture);
  if (capture?.recordingError) {
    capture.loopProcessor?.close();
    capture.loopProcessor = null;
    capture.encoder?.close();
    capture.encoder = null;
    throw capture.recordingError;
  }
  if (!capture?.loopProcessor || !capture.encodedFrames) return null;
  try { return await capture.loopProcessor.finalize(); }
  finally {
    capture.loopProcessor = null;
    capture.encoder?.close();
    capture.encoder = null;
  }
}

function discardLiveCaptureRecording(capture) {
  if (capture?.timer) clearInterval(capture.timer);
  if (capture?.durationTimer) clearTimeout(capture.durationTimer);
  if (capture?.matchingTimer) clearTimeout(capture.matchingTimer);
  if (capture?.dock) void stopDockCursorlessCapture(capture).catch(() => {});
  capture?.loopProcessor?.close();
  capture?.encoder?.close();
  if (capture) { capture.encoder = null; capture.loopProcessor = null; capture.timer = null; capture.durationTimer = null; capture.matchingTimer = null; capture.recordingCrop = null; }
}

async function toggleLiveCapture(sessionId) {
  const capture = state.captureSession;
  if (!capture || capture.sessionId !== sessionId) return;
  if (capture.phase === 'ready') {
    capture.phase = 'starting-recording';
    updateLiveCaptureStartingUi(capture);
    await reportLiveCaptureStatus(capture, { state: 'starting' });
    try { await startLiveCaptureRecording(capture); }
    catch (error) {
      if (state.captureSession === capture && capture.phase === 'starting-recording') {
        await cancelLiveCapture(readableError(error, 'WebM recording could not start.'));
      } else {
        discardLiveCaptureRecording(capture);
        stopLiveCaptureStream(capture);
        await desktop?.releaseCapture(capture.sessionId).catch(() => {});
      }
      return;
    }
    if (state.captureSession !== capture || capture.phase !== 'starting-recording') {
      discardLiveCaptureRecording(capture);
      stopLiveCaptureStream(capture);
      await desktop?.releaseCapture(capture.sessionId).catch(() => {});
      return;
    }
    capture.phase = 'recording';
    updateLiveCaptureRecordingUi(capture);
    await reportLiveCaptureStatus(capture, { state: 'recording', startedAt: Date.now() });
    capture.durationTimer = setTimeout(() => {
      if (state.captureSession === capture && ['recording', 'matching'].includes(capture.phase)) void completeLiveCaptureDecision(capture, 'fallback', 'Maximum recording duration reached.');
    }, LIVE_CAPTURE_MAX_DURATION_MS);
  } else if (capture.phase === 'recording') void requestLiveCaptureStop(capture);
  else if (capture.phase === 'matching') void finishLiveCapture();
  else if (capture.phase === 'starting-recording') void cancelLiveCapture();
}

function requestLiveCaptureStop(capture = state.captureSession) {
  if (!capture || capture.phase !== 'recording' || !capture.loopProcessor) return;
  capture.phase = 'matching';
  capture.finishRequested = false;
  const remainingCaptureTime = Math.max(0, LIVE_CAPTURE_MAX_DURATION_MS - (performance.now() - capture.startedAt));
  const searchDuration = Math.min(capture.loopSearchSeconds * 1_000, remainingCaptureTime);
  const completionDelay = Math.min(searchDuration + Math.ceil(LIVE_CAPTURE_LOOP_MATCH_AFTER_FRAMES * 1_000 / LIVE_CAPTURE_FPS), remainingCaptureTime);
  capture.loopSearchDurationMs = searchDuration;
  capture.loopDeadline = performance.now() + searchDuration;
  capture.loopProcessor.beginSearch({ requestedIndex: capture.loopProcessor.acceptedFrames, deadline: capture.loopDeadline });
  capture.matchingTimer = setTimeout(() => {
    if (state.captureSession === capture && capture.phase === 'matching') void completeLiveCaptureDecision(capture, capture.loopProcessor.completeSearch());
  }, completionDelay);
  updateLiveCaptureMatchingUi(capture);
  void reportLiveCaptureStatus(capture, { state: 'matching', deadline: Date.now() + completionDelay });
}

function setLiveCaptureFramingDisabled(disabled) {
  document.querySelectorAll('[data-action="capture-draw"], [data-action="capture-center"], [data-action="capture-reset"], [data-capture-coordinate], .capture-precision [data-capture-number-step]').forEach((control) => { control.disabled = disabled; });
  const selection = document.querySelector('#capture-selection');
  if (selection) {
    selection.tabIndex = disabled ? -1 : 0;
    selection.setAttribute('aria-disabled', String(disabled));
  }
}

function setLiveCaptureLoopSearchDisabled(disabled) {
  document.querySelectorAll('#capture-loop-search-seconds, [data-capture-number-target="capture-loop-search-seconds"]').forEach((control) => { control.disabled = disabled; });
}

function updateLiveCaptureStartingUi(capture) {
  const status = document.querySelector('#capture-status');
  const shortcut = document.querySelector('#capture-shortcut');
  if (status) status.textContent = 'Starting the high-quality video encoder.';
  if (shortcut) shortcut.disabled = true;
  setLiveCaptureLoopSearchDisabled(true);
  setLiveCaptureDrawMode(false);
  setLiveCaptureFramingDisabled(true);
}

function updateLiveCaptureRecordingStatus(capture, force = false) {
  const status = document.querySelector('#capture-status');
  const second = capture.startedAt ? Math.floor((performance.now() - capture.startedAt) / 1000) : 0;
  if (!status || capture.phase !== 'recording' || (!force && capture.lastStatusSecond === second)) return;
  capture.lastStatusSecond = second;
  status.textContent = liveCaptureRecordingStatus(capture);
}

function updateLiveCaptureRecordingUi(capture) {
  const status = document.querySelector('#capture-status');
  const shortcut = document.querySelector('#capture-shortcut');
  const controls = document.querySelector('.capture-footer > div');
  if (status) status.setAttribute('aria-live', 'off');
  updateLiveCaptureRecordingStatus(capture, true);
  if (shortcut) shortcut.disabled = true;
  setLiveCaptureLoopSearchDisabled(true);
  setLiveCaptureFramingDisabled(true);
  if (controls) controls.innerHTML = '<button class="outline-button" data-action="close-modal">Cancel</button><button class="danger-button" data-action="capture-stop">Stop recording</button>';
}

function updateLiveCaptureMatchingUi(capture) {
  const status = document.querySelector('#capture-status');
  const controls = document.querySelector('.capture-footer > div');
  if (status) { status.setAttribute('aria-live', 'polite'); status.textContent = liveCaptureMatchingStatus(capture); }
  setLiveCaptureLoopSearchDisabled(true);
  setLiveCaptureFramingDisabled(true);
  if (controls) controls.innerHTML = '<button class="outline-button" data-action="close-modal">Cancel</button><button class="danger-button" data-action="capture-stop">Finish now</button>';
}

function updateLiveCapturePreparingUi() {
  const status = document.querySelector('#capture-status');
  if (status) { status.setAttribute('aria-live', 'polite'); status.textContent = 'Preparing smooth loop...'; }
}

function updateLiveCaptureFinishingUi() {
  const status = document.querySelector('#capture-status');
  const controls = document.querySelector('.capture-footer > div');
  if (status) { status.setAttribute('aria-live', 'polite'); status.textContent = 'Encoding and saving the live portrait.'; }
  setLiveCaptureLoopSearchDisabled(true);
  setLiveCaptureFramingDisabled(true);
  if (controls) controls.innerHTML = '<button class="outline-button" data-action="close-modal">Cancel</button>';
}

async function finishLiveCapture(reason = '') {
  const capture = state.captureSession;
  if (!capture) return;
  if (capture.phase === 'recording') return requestLiveCaptureStop(capture);
  if (capture.phase === 'matching' && !capture.loopProcessor?.isReady) {
    capture.finishRequested = true;
    updateLiveCapturePreparingUi();
    return;
  }
  return completeLiveCaptureDecision(capture, capture.loopProcessor?.decision || 'fallback', reason);
}

async function completeLiveCaptureDecision(capture, decision, reason = '') {
  const character = liveCaptureCharacter(capture);
  if (!capture || state.captureSession !== capture || ['finishing', 'completing'].includes(capture.phase)) return;
  if (!character) return cancelLiveCapture('The character selected for capture no longer exists.');
  if (decision !== 'natural') capture.loopProcessor?.forceFallback();
  capture.phase = 'finishing';
  updateLiveCaptureFinishingUi();
  try {
    const videoPromise = stopLiveCaptureRecording(capture);
    await reportLiveCaptureStatus(capture, { state: 'saving' });
    const video = await videoPromise;
    if (state.captureSession !== capture || capture.phase !== 'finishing') {
      stopLiveCaptureStream(capture);
      await desktop?.releaseCapture(capture.sessionId).catch(() => {});
      return;
    }
    if (!video) throw new Error('Live portrait capture did not contain any video frames.');
    const selected = await desktop.finishCapture(capture.sessionId, character.id, video);
    if (state.captureSession !== capture || capture.phase !== 'finishing') {
      await desktop.deleteImage(selected.path).catch(() => {});
      await desktop.completeCapture(capture.sessionId, { state: 'cancelled' }).catch(() => {});
      return;
    }
    stopLiveCaptureStream(capture);
    capture.phase = 'completing';
    updateLiveCaptureFinishingUi();
    let saved = false;
    try {
      saved = await appendPortrait(character, selected, reason || 'Live CK3 portrait added.', true);
      if (saved && capture.dock && dockWorkflow?.draftId === capture.dockDraftId) dockWorkflow.expectedModified = character.modified;
    }
    finally {
      if (state.captureSession === capture) {
        await desktop.completeCapture(capture.sessionId, saved
          ? { state: 'saved' }
          : { state: 'failed', message: 'The portrait could not be added to the archive.' });
        state.captureSession = null;
        state.modal = null;
        render('modal');
      }
    }
  }
  catch (error) {
    if (state.captureSession === capture) await cancelLiveCapture(readableError(error, 'The live portrait could not be saved.'));
    else showToast(readableError(error, 'The live portrait could not be saved.'), 'info');
  }
}

function stopLiveCaptureStream(capture) {
  if (capture?.timer) clearInterval(capture.timer);
  if (capture?.durationTimer) clearTimeout(capture.durationTimer);
  if (capture?.matchingTimer) clearTimeout(capture.matchingTimer);
  if (capture) { capture.timer = null; capture.durationTimer = null; capture.matchingTimer = null; }
  cleanupLiveCapturePreview(capture);
  capture?.stream?.getTracks().forEach((track) => track.stop());
  capture?.workspace?.remove();
  if (capture) capture.workspace = null;
}
async function releaseLiveCapture(failureMessage = '', capture = state.captureSession) {
  if (!capture) return false;
  capture.phase = 'releasing';
  discardLiveCaptureRecording(capture);
  stopLiveCaptureStream(capture);
  if (capture.sessionId) await desktop?.releaseCapture(capture.sessionId, failureMessage).catch(() => {});
  return true;
}
async function releaseDockCapture(expected = null) {
  const capture = state.captureSession;
  if (!capture?.dock || (typeof expected === 'string' ? capture.dockDraftId !== expected : expected && capture !== expected)) return false;
  return cancelLiveCapture('', capture);
}
async function cancelLiveCapture(message = '', capture = state.captureSession) {
  if (!capture || state.captureSession !== capture) return false;
  const dock = Boolean(capture.dock);
  /* Release the renderer's busy state before waiting for an operating-system IPC reply.
       A delayed reply must not prevent a retry or hold the next dock command hostage. */
  state.captureSession = null;
  state.modal = null;
  render('modal');
  await releaseLiveCapture(message, capture);
  if (message && !dock) showToast(message, 'info');
  return true;
}
