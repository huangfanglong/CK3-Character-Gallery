const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const crypto = require('node:crypto');
const delayImmediate = () => new Promise((resolve) => setImmediate(resolve));

const context = {
  console, crypto, AbortController, setTimeout, clearTimeout,
  state: {
    galleries: [{ name: 'Court', characters: [] }], activeGallery: 'Court', activeId: null,
    focusContext: 'character', selectedVariantIndex: null, preview: false, modal: null,
    sort: 'recent', allGalleries: false, captureSession: null, cropSession: null,
    imageUrls: new Map(), favorites: new Set(),
  },
  dockUpdates: [], deletedImages: [],
  desktop: { updateGameDock(patch) { context.dockUpdates.push(patch); }, },
  saveResult: true,
  render() {}, showToast() {}, cancelBatchSelection() {},
  isValidCk3Dna: (value) => typeof value === 'string' && Boolean(value),
  readableError: (error, fallback) => error?.message || fallback,
  dockCaptureFraming: ({ crop, video }) => ({
    crop: { centerX: (crop.x + crop.size / 2) / video.videoWidth, centerY: (crop.y + crop.size / 2) / video.videoHeight, size: crop.size / Math.min(video.videoWidth, video.videoHeight) },
    sourceSize: { width: video.videoWidth, height: video.videoHeight },
  }),
  characterForPortraitTarget(target) { return context.state.galleries.find((gallery) => gallery.name === target?.galleryName)?.characters.find((character) => character.id === target?.characterId) || null; },
  resetSelection(id = null) { context.state.activeId = id; context.state.focusContext = 'character'; context.state.selectedVariantIndex = null; },
  cleanupUnusedPortraits: async (paths) => { context.deletedImages.push(...paths); return 0; },
  bindCharacterGallery(id) { const gallery = context.state.galleries.find((item) => item.characters.some((character) => character.id === id)); if (gallery) context.state.activeGallery = gallery.name; },
  startDockLiveCapture: async (workflow) => { context.state.captureSession = { dock: true, dockDraftId: workflow.draftId, phase: 'ready', loopSearchSeconds: 2, crop: { x: 100, y: 0, size: 500 }, video: { videoWidth: 1000, videoHeight: 500 } }; },
  setLiveCaptureLoopSearchSeconds(value) {
    context.state.captureSession.loopSearchSeconds = value;
    return context.state.captureSession.loopSearchSeconds;
  },
  captureDockSnapshot: async () => true,
  toggleLiveCapture: async () => {},
  releaseDockCapture: async (expectedDraftId) => {
    if (expectedDraftId && context.state.captureSession?.dockDraftId !== expectedDraftId) return false;
    context.state.captureSession = null;
    return true;
  },
};
context.getGallery = () => context.state.galleries.find((gallery) => gallery.name === context.state.activeGallery) || context.state.galleries[0];
context.saveLibrary = async () => context.saveResult;
vm.createContext(context);
for (const file of ['character-records.js', 'game-dock-workflow.js']) vm.runInContext(fs.readFileSync(require.resolve(`../renderer/${file}`), 'utf8'), context);

(async () => {
  const created = await context.processGameDockCommand({ operationId: 'op-1', type: 'create-record', payload: { draftId: 'draft-1', name: 'Ragnhild of Jorvik', dna: 'valid-dna', collection: 'Court', gameHwnd: '42' } });
  assert.equal(created.ok, true, JSON.stringify(created));
  const character = context.state.galleries[0].characters[0];
  assert.equal(character.name, 'Ragnhild of Jorvik', 'Creation uses the name edited inline in the dock.');
  assert.equal(character.dna, 'valid-dna');
  assert.equal(context.dockUpdates.at(-1).mode, 'framing');
  assert.deepEqual({ ...context.dockUpdates.at(-1).sourceSize }, { width: 1000, height: 500 }, 'Framing publishes the area the dock can frame.');
  assert.equal(context.dockUpdates.at(-1).crop.centerX, .35);
  assert.equal(context.dockUpdates.at(-1).loopSearchSeconds, 2, 'Framing publishes the capture session’s current loop-search setting.');
  assert.equal(context.state.activeId, null);
  const loopSearch = await context.processGameDockCommand({ operationId: 'loop-1', type: 'set-loop-search', payload: { draftId: 'draft-1', seconds: 7 } });
  assert.equal(loopSearch.ok, true, JSON.stringify(loopSearch));
  assert.equal(context.state.captureSession.loopSearchSeconds, 7, 'The dock changes the actual recording session setting.');
  assert.equal(context.dockUpdates.at(-1).loopSearchSeconds, 7, 'The normalized value is published back to the dock.');
  context.state.captureSession.phase = 'recording';
  const lockedLoopSearch = await context.processGameDockCommand({ operationId: 'loop-2', type: 'set-loop-search', payload: { draftId: 'draft-1', seconds: 9 } });
  assert.equal(lockedLoopSearch.ok, false, 'A recording session cannot change its loop-search duration.');
  assert.equal(context.state.captureSession.loopSearchSeconds, 7);
  context.state.captureSession.phase = 'ready';

  const undo = await context.processGameDockCommand({ operationId: 'op-2', type: 'undo-create', payload: { draftId: 'draft-1' } });
  assert.equal(undo.ok, true);
  assert.equal(context.state.galleries[0].characters.length, 0);
  const staleUndo = await context.processGameDockCommand({ operationId: 'op-3', type: 'undo-create', payload: { draftId: 'draft-1' } });
  assert.equal(staleUndo.ok, false);

  const dnaOnly = await context.processGameDockCommand({ operationId: 'op-4', type: 'create-record', payload: { draftId: 'draft-2', name: 'DNA only', dna: 'dna-2', collection: 'Court', frame: false, gameHwnd: '42' } });
  assert.equal(dnaOnly.ok, true);
  assert.equal(context.dockUpdates.at(-1).mode, 'success');
  assert.ok(context.dockUpdates.at(-1).undoUntil > Date.now());
  assert.equal(context.state.galleries[0].characters[0].name, 'DNA only');
  const expiredUndo = await context.processGameDockCommand({ operationId: 'op-expired-undo', type: 'undo-create', payload: { draftId: 'draft-2', undoUntil: Date.now() - 1 } });
  assert.equal(expiredUndo.ok, false);
  assert.match(expiredUndo.error, /expired/);
  assert.equal(context.state.galleries[0].characters.length, 1, 'An expired Undo cannot delete the committed character.');

  context.state.modal = 'unrelated editor';
  const unrelatedCapture = { dock: true, dockDraftId: 'unrelated-capture' };
  context.state.captureSession = unrelatedCapture;
  const busy = await context.processGameDockCommand({ operationId: 'op-6', type: 'create-record', payload: { draftId: 'draft-3', name: 'Keep this name', dna: 'dna-3', collection: 'Court', frame: false, gameHwnd: '42' } });
  assert.equal(busy.ok, false);
  assert.match(busy.error, /Finish or cancel/);
  assert.equal(context.state.galleries[0].characters.length, 1);
  assert.equal(context.state.modal, 'unrelated editor');
  assert.equal(context.state.captureSession, unrelatedCapture, 'A blocked draft cannot release another workflow’s active capture.');
  context.state.modal = null;
  context.state.captureSession = null;
  const busyRetry = await context.processGameDockCommand({ operationId: 'op-6-retry', type: 'retry', payload: { draftId: 'draft-3' } });
  assert.equal(busyRetry.ok, true, JSON.stringify(busyRetry));
  assert.equal(context.state.galleries[0].characters.length, 2, 'Retry creates the blocked draft once.');
  assert.equal(context.state.galleries[0].characters.at(-1).name, 'Keep this name', 'Retry retains the name entered before the busy error.');
  const busyUndo = await context.processGameDockCommand({ operationId: 'op-6-undo', type: 'undo-create', payload: { draftId: 'draft-3' } });
  assert.equal(busyUndo.ok, true);
  assert.equal(context.state.galleries[0].characters.length, 1);

  const missing = await context.processGameDockCommand({ operationId: 'op-7', type: 'create-record', payload: { draftId: 'draft-4', dna: 'dna', collection: 'Deleted', gameHwnd: '42' } });
  assert.equal(missing.ok, false);
  assert.equal(context.state.galleries[0].characters.length, 1);
  context.state.captureSession = null;
  const stale = await context.processGameDockCommand({ operationId: 'op-8', type: 'create-record', payload: { draftId: 'draft-5', dna: 'dna-5', collection: 'Court', gameHwnd: '42', frame: false } });
  assert.equal(stale.ok, true);
  const previousDraftUndo = await context.processGameDockCommand({ operationId: 'op-9', type: 'undo-create', payload: { draftId: 'draft-2' } });
  assert.equal(previousDraftUndo.ok, false, 'A new quick-add must invalidate the previous draft Undo state.');
  assert.equal(context.state.galleries[0].characters.length, 2);

  context.drawDockCursorlessSnapshot = async (capture) => { capture.usedCursorlessSnapshot = true; return true; };
  context.hasMaximumPortraits = () => false;
  context.desktop.saveCroppedImage = async (characterId, payload) => {
    assert.equal(characterId, context.state.galleries[0].characters.at(-1).id);
    assert.equal(payload.size, 450);
    return { path: 'dock-portrait.png', url: 'file:///dock-portrait.png' };
  };
  context.appendPortrait = async (character, selected) => {
    if (!context.appendResult && context.appendResult !== undefined) return false;
    character.images = [selected.path];
    character.modified += 1;
    return true;
  };
  context.appendResult = true;
  const snapshotCapture = { dock: true, dockDraftId: 'draft-5', phase: 'ready', canvas: { toDataURL: () => 'data:image/png;base64,AA==' } };
  context.state.captureSession = snapshotCapture;
  const snapshot = await context.processGameDockCommand({ operationId: 'op-10', type: 'snapshot', payload: { draftId: 'draft-5' } });
  assert.equal(snapshot.ok, true);
  assert.equal(snapshotCapture.usedCursorlessSnapshot, true, 'Dock snapshots use the cursor-free native frame path.');
  assert.equal(context.state.galleries[0].characters.at(-1).images[0], 'dock-portrait.png');
  assert.equal(context.dockUpdates.at(-1).mode, 'success');

  const failedCreate = await context.processGameDockCommand({ operationId: 'op-11', type: 'create-record', payload: { draftId: 'draft-6', dna: 'dna-6', collection: 'Court', frame: false, gameHwnd: '42' } });
  assert.equal(failedCreate.ok, true);
  const failedCharacter = context.state.galleries[0].characters.at(-1);
  context.state.captureSession = { dock: true, dockDraftId: 'draft-6', phase: 'ready', canvas: { toDataURL: () => 'data:image/png;base64,AA==' } };
  context.appendResult = false;
  const failedSnapshot = await context.processGameDockCommand({ operationId: 'op-12', type: 'snapshot', payload: { draftId: 'draft-6' } });
  assert.equal(failedSnapshot.ok, false);
  assert.equal(failedCharacter.images?.length || 0, 0);
  assert.ok(context.deletedImages.includes('dock-portrait.png'), 'A failed archive append removes the newly written snapshot.');

  const countBeforeRetry = context.state.galleries[0].characters.length;
  context.startDockLiveCapture = async () => { throw new Error('Capture unavailable'); };
  const failedStart = await context.processGameDockCommand({ operationId: 'op-13', type: 'create-record', payload: { draftId: 'draft-7', dna: 'dna-7', collection: 'Court', gameHwnd: '42' } });
  assert.equal(failedStart.ok, false);
  assert.equal(context.state.galleries[0].characters.length, countBeforeRetry + 1);
  context.startDockLiveCapture = async (workflow) => { context.state.captureSession = { dock: true, dockDraftId: workflow.draftId, phase: 'ready', loopSearchSeconds: 2, crop: { x: 100, y: 0, size: 500 }, video: { videoWidth: 1000, videoHeight: 500 } }; };
  const retryCharacter = context.state.galleries[0].characters.at(-1);
  const createdModified = retryCharacter.modified;
  retryCharacter.modified += 1;
  const retry = await context.processGameDockCommand({ operationId: 'op-14', type: 'retry', payload: { draftId: 'draft-7' } });
  assert.equal(retry.ok, true);
  assert.equal(context.state.galleries[0].characters.length, countBeforeRetry + 1, 'Retrying capture must not duplicate the saved character.');
  const changedUndo = await context.processGameDockCommand({ operationId: 'op-15', type: 'undo-create', payload: { draftId: 'draft-7' } });
  assert.equal(changedUndo.ok, false, 'A capture retry must not make an externally changed character eligible for Undo.');
  assert.match(changedUndo.error, /changed since it was created/);
  assert.equal(retryCharacter.modified, createdModified + 1);
  assert.equal(context.state.galleries[0].characters.at(-1), retryCharacter);

  /* CK3 gets a new window when it restarts, so the failed action must not go back to the old one. */
  context.state.captureSession = null;
  const workingCapture = context.startDockLiveCapture;
  const attemptedWindows = [];
  let currentWindow = '200';
  context.startDockLiveCapture = async (workflow, gameHwnd) => {
    attemptedWindows.push(gameHwnd);
    if (gameHwnd !== currentWindow) throw new Error('The foreground CK3 window has changed. Start the capture again.');
    return workingCapture(workflow, gameHwnd);
  };
  const beforeRestart = context.state.galleries[0].characters.length;
  const lostWindow = await context.processGameDockCommand({ operationId: 'op-restart-1', type: 'create-record', payload: { draftId: 'draft-restart', dna: 'dna-restart', collection: 'Court', gameHwnd: '100' } });
  assert.equal(lostWindow.ok, false);
  const afterRestart = await context.processGameDockCommand({ operationId: 'op-restart-2', type: 'retry', payload: { draftId: 'draft-restart', gameHwnd: '200' } });
  assert.equal(afterRestart.ok, true, JSON.stringify(afterRestart));
  assert.deepEqual(attemptedWindows, ['100', '200'], 'Try again uses the CK3 window that is open now.');
  assert.equal(context.state.galleries[0].characters.length, beforeRestart + 1, 'The retry frames the character that was already saved.');
  context.state.captureSession = null;
  currentWindow = '300';
  assert.equal((await context.processGameDockCommand({ operationId: 'op-restart-3', type: 'retry', payload: { draftId: 'draft-restart', gameHwnd: '' } })).ok, false);
  assert.equal(attemptedWindows.at(-1), '200', 'Without a current window the last known one is checked again.');
  context.startDockLiveCapture = workingCapture;

  context.state.captureSession = null;
  const stalledCount = context.state.galleries[0].characters.length;
  let lateCapture = null;
  context.startDockLiveCapture = (_workflow, _hwnd, { signal }) => new Promise((resolve, reject) => {
    lateCapture = resolve;
    signal.addEventListener('abort', () => {
      const error = new Error('Capture cancelled.');
      error.name = 'AbortError';
      reject(error);
    }, { once: true });
  });
  const stalled = context.handleGameDockCommand({ operationId: 'op-16', type: 'create-record', payload: { draftId: 'draft-8', name: 'Test', dna: 'dna-8', collection: 'Court', gameHwnd: '42' } });
  for (let attempt = 0; attempt < 20 && !lateCapture; attempt += 1) await delayImmediate();
  assert.equal(typeof lateCapture, 'function', 'The capture really is stalled when Cancel is requested.');
  assert.equal(context.cancelGameDockDraft({ draftId: 'draft-8' }), true);
  const cancelled = await stalled;
  assert.equal(cancelled.cancelled, true, 'Cancel retires the queued command instead of waiting forever.');
  assert.equal(context.state.galleries[0].characters.length, stalledCount + 1, 'Cancel preserves the already-created character.');
  const patchesBeforeLateCompletion = context.dockUpdates.length;
  lateCapture();
  await delayImmediate();
  assert.equal(context.dockUpdates.length, patchesBeforeLateCompletion, 'Late capture completion cannot publish framing after Cancel.');
  context.startDockLiveCapture = async (workflow) => { context.state.captureSession = { dock: true, dockDraftId: workflow.draftId, phase: 'ready', loopSearchSeconds: 2, crop: { x: 100, y: 0, size: 500 }, video: { videoWidth: 1000, videoHeight: 500 } }; };
  const retried = await context.handleGameDockCommand({ operationId: 'op-17', type: 'create-record', payload: { draftId: 'draft-8', name: 'Test', dna: 'dna-8', collection: 'Court', gameHwnd: '42' } });
  assert.equal(retried.ok, true);
  assert.equal(context.state.galleries[0].characters.length, stalledCount + 1, 'Retrying the same draft reuses its saved record.');

  context.state.captureSession = null;
  const normalSave = context.saveLibrary;
  let finishSave = null;
  context.saveLibrary = () => new Promise((resolve) => { finishSave = resolve; });
  const savingCount = context.state.galleries[0].characters.length;
  const saving = context.handleGameDockCommand({ operationId: 'op-18', type: 'create-record', payload: { draftId: 'draft-9', name: 'Late save', dna: 'dna-9', collection: 'Court', frame: false, gameHwnd: '42' } });
  for (let attempt = 0; attempt < 20 && !finishSave; attempt += 1) await delayImmediate();
  assert.equal(context.state.galleries[0].characters.length, savingCount + 1);
  context.cancelGameDockDraft({ draftId: 'draft-9' });
  assert.equal((await saving).cancelled, true, 'Cancelling a stalled archive save releases the command queue.');
  const patchesBeforeLateSave = context.dockUpdates.length;
  finishSave(true);
  for (let attempt = 0; attempt < 20 && !context.dockWorkflowCharacter(); attempt += 1) await delayImmediate();
  assert.equal(context.dockUpdates.length, patchesBeforeLateSave, 'A late save cannot reopen a cancelled dock.');
  assert.equal(context.state.galleries[0].characters.length, savingCount + 1, 'Late persistence still preserves the character.');
  context.saveLibrary = normalSave;
  const retriedSave = await context.handleGameDockCommand({ operationId: 'op-19', type: 'create-record', payload: { draftId: 'draft-9', name: 'Late save', dna: 'dna-9', collection: 'Court', frame: false, gameHwnd: '42' } });
  assert.equal(retriedSave.ok, true);
  assert.equal(context.state.galleries[0].characters.length, savingCount + 1, 'A late save and retry cannot create duplicate records.');

  const beforeQueuedCancel = context.state.galleries[0].characters.length;
  const queued = context.handleGameDockCommand({ operationId: 'op-20', type: 'create-record', payload: { draftId: 'draft-10', name: 'Too late', dna: 'dna-10', collection: 'Court', frame: false, gameHwnd: '42' } });
  context.cancelGameDockDraft({ draftId: 'draft-10', operationIds: ['op-20'] });
  assert.equal((await queued).cancelled, true);
  assert.equal(context.state.galleries[0].characters.length, beforeQueuedCancel, 'A command cancelled before queue execution never creates a record.');

  const beforeDiscard = context.state.galleries[0].characters.length;
  const preexisting = [...context.state.galleries[0].characters];
  const framedDiscard = await context.handleGameDockCommand({ operationId: 'op-discard-framing', type: 'create-record', payload: { draftId: 'draft-discard', name: 'Discard me', dna: 'dna-discard', collection: 'Court', frame: true, gameHwnd: '42' } });
  assert.equal(framedDiscard.ok, true);
  assert.equal(context.state.galleries[0].characters.length, beforeDiscard + 1);
  const discardedCharacter = context.state.galleries[0].characters.at(-1);
  await context.discardGameDockDraft({ draftId: 'draft-discard', reason: 'discard', operationIds: [] });
  assert.equal(context.state.galleries[0].characters.length, beforeDiscard, 'The framing X removes the record created by that dock draft.');
  assert.equal(context.state.galleries[0].characters.includes(discardedCharacter), false);
  assert.ok(preexisting.every((character) => context.state.galleries[0].characters.includes(character)), 'Discarding a draft preserves every preexisting character.');

  const normalDiscardSave = context.saveLibrary;
  let finishDiscardedSave = null;
  context.saveLibrary = () => new Promise((resolve) => { finishDiscardedSave = resolve; });
  const beforeLateDiscard = context.state.galleries[0].characters.length;
  const lateDiscardCommand = context.handleGameDockCommand({ operationId: 'op-discard-late-save', type: 'create-record', payload: { draftId: 'draft-discard-late', name: 'Late discard', dna: 'dna-late-discard', collection: 'Court', frame: false, gameHwnd: '42' } });
  for (let attempt = 0; attempt < 20 && !finishDiscardedSave; attempt += 1) await delayImmediate();
  assert.equal(typeof finishDiscardedSave, 'function');
  const lateDiscardedCharacter = context.state.galleries[0].characters.at(-1);
  const lateDiscard = context.discardGameDockDraft({ draftId: 'draft-discard-late', reason: 'discard', operationIds: ['op-discard-late-save'] });
  assert.equal((await lateDiscardCommand).cancelled, true, 'The X releases a creation command whose save is still outstanding.');
  finishDiscardedSave(true);
  context.saveLibrary = normalDiscardSave;
  await lateDiscard;
  assert.equal(context.state.galleries[0].characters.length, beforeLateDiscard, 'A save that finishes after the X is rolled back instead of leaving a character behind.');
  assert.equal(context.state.galleries[0].characters.includes(lateDiscardedCharacter), false);

  vm.runInContext('dockWorkflow = null; dockActiveCreate = null;', context);
  context.state.galleries.push({ name: 'Sidecasts', characters: [] });
  context.state.gameDockPreferences = { collection: 'Sidecasts' };
  context.publishDockState({ draftId: 'live-import-draft', dnaReady: true, liveImported: true });
  assert.equal(context.dockUpdates.at(-1).collection, 'Sidecasts', 'An imported draft must keep the dock destination, not switch to the main window gallery.');
  context.state.gameDockPreferences.collection = 'Deleted preference';
  context.publishDockState();
  assert.equal(context.dockUpdates.at(-1).collection, 'Court', 'A stale dock preference cannot override the available real collections.');

  const librarySyncs = [];
  context.desktop.syncGameDockLibrary = async (collections) => { librarySyncs.push(JSON.parse(JSON.stringify(collections))); return true; };
  context.syncGameDockLibrary();
  assert.deepEqual(librarySyncs.at(-1), [{ name: 'Court' }, { name: 'Sidecasts' }]);
  vm.runInContext("dockWorkflow = { draftId: 'renamed-draft', galleryName: 'Court' };", context);
  context.state.galleries[0].name = 'Court of Tunis';
  context.syncGameDockLibrary();
  assert.deepEqual(librarySyncs.at(-1), [{ name: 'Court of Tunis', previousName: 'Court' }, { name: 'Sidecasts' }], 'The dock learns which collection was renamed.');
  assert.equal(vm.runInContext('dockWorkflow.galleryName', context), 'Court of Tunis', 'An open draft follows the rename too.');
  context.syncGameDockLibrary();
  assert.deepEqual(librarySyncs.at(-1), [{ name: 'Court of Tunis' }, { name: 'Sidecasts' }], 'A rename is reported once.');

  /* Try again repeats the stored action. Its destination follows a rename, but never becomes
     another collection: a deleted one has to be reported. */
  vm.runInContext('dockWorkflow = null; dockActiveCreate = null;', context);
  context.state.captureSession = null;
  context.state.modal = 'open editor';
  const recordsIn = (index) => context.state.galleries[index].characters.length;
  const [beforeRename, elsewhere] = [recordsIn(0), recordsIn(1)];
  const refused = await context.processGameDockCommand({ operationId: 'op-rename-1', type: 'create-record', payload: { draftId: 'draft-rename', dna: 'dna-rename', collection: 'Court of Tunis', gameHwnd: '1', frame: false } });
  assert.equal(refused.ok, false);
  context.state.modal = null;
  context.state.galleries[0].name = 'Tunis';
  context.syncGameDockLibrary();
  const renamedRetry = await context.processGameDockCommand({ operationId: 'op-rename-2', type: 'retry', payload: { draftId: 'draft-rename', collection: 'Tunis' } });
  assert.equal(renamedRetry.ok, true, JSON.stringify(renamedRetry));
  assert.deepEqual([recordsIn(0), recordsIn(1)], [beforeRename + 1, elsewhere], 'Try again saves into the renamed collection.');
  vm.runInContext('dockWorkflow = null; dockActiveCreate = null;', context);
  context.state.modal = 'open editor';
  await context.processGameDockCommand({ operationId: 'op-delete-1', type: 'create-record', payload: { draftId: 'draft-delete', dna: 'dna-delete', collection: 'Tunis', gameHwnd: '1', frame: false } });
  context.state.modal = null;
  context.state.galleries.shift();
  context.syncGameDockLibrary();
  const deletedRetry = await context.processGameDockCommand({ operationId: 'op-delete-2', type: 'retry', payload: { draftId: 'draft-delete', collection: 'Sidecasts' } });
  assert.equal(deletedRetry.ok, false, 'The destination was deleted meanwhile.');
  assert.equal(recordsIn(0), elsewhere, 'Try again never saves into a collection the user did not choose.');
  console.log('Game dock workflow tests passed: creation, Undo, snapshots, safe retry, CK3 restarts, cancellation, duplicate prevention, renamed collections, and persistent dock destinations.');
})().catch((error) => { console.error(error); process.exitCode = 1; });
