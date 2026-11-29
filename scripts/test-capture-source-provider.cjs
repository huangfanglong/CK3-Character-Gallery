const assert = require('node:assert/strict');
const { CaptureSourceProvider } = require('../electron/capture-source-provider.cjs');

function deferred() {
  let resolve;
  let reject;
  const promise = new Promise((_resolve, _reject) => { resolve = _resolve; reject = _reject; });
  return { promise, reject, resolve };
}

function source(id, name = 'Crusader Kings III') {
  return { id, name, thumbnail: { toDataURL: () => `thumbnail:${id}` } };
}

(async () => {
  const calls = [];
  const first = deferred();
  const capturer = { getSources(options) { calls.push(options); return calls.length === 1 ? first.promise : Promise.resolve([source('window:42:0')]); } };
  const provider = new CaptureSourceProvider(capturer);
  const warmed = provider.prewarm('42', 'draft-1');
  assert.equal(provider.prewarm('42', 'draft-1'), warmed, 'Repeated events for one draft share the same enumeration.');
  assert.equal(provider.list('42'), warmed, 'Create consumes the already-started source query.');
  assert.equal(calls.length, 1);
  assert.deepEqual(calls[0].thumbnailSize, { width: 0, height: 0 }, 'The dock never requests window thumbnails.');
  first.resolve([source('window:42:0'), source('window:99:0'), source('window:43:0', 'Other window')]);
  assert.deepEqual(await warmed, [{ id: 'window:42:0', name: 'Crusader Kings III', thumbnail: '' }]);
  assert.equal(provider.get('window:42:0').id, 'window:42:0');
  assert.equal(provider.get('window:99:0'), undefined, 'Other processes are not exposed to the capture session.');

  await provider.list('42');
  assert.equal(calls.length, 2, 'A consumed pre-warm is not reused by a later retry.');
  assert.deepEqual(calls[1].thumbnailSize, { width: 0, height: 0 });

  const modalSources = await provider.list();
  assert.equal(calls.length, 3);
  assert.deepEqual(calls[2].thumbnailSize, { width: 320, height: 180 }, 'The visual modal picker retains thumbnails.');
  assert.equal(modalSources[0].thumbnail, 'thumbnail:window:42:0');

  const failed = deferred();
  const retry = deferred();
  const retryCalls = [];
  const retryProvider = new CaptureSourceProvider({ getSources() { retryCalls.push(true); return retryCalls.length === 1 ? failed.promise : retry.promise; } });
  const unavailable = retryProvider.prewarm('42');
  retryProvider.list('42').catch(() => {});
  failed.reject(new Error('temporarily unavailable'));
  await assert.rejects(unavailable, /temporarily unavailable/);
  const fresh = retryProvider.list('42');
  retry.resolve([source('window:42:0')]);
  assert.equal((await fresh).length, 1, 'A failed pre-warm does not poison the next attempt.');

  const staleProvider = new CaptureSourceProvider({ getSources: () => Promise.resolve([source('window:42:0')]) });
  staleProvider.prewarm('42');
  const changedWindow = staleProvider.list('43');
  assert.equal((await changedWindow).length, 0, 'A changed CK3 hwnd never consumes the old window’s sources.');

  const draftQueries = [];
  const draftProvider = new CaptureSourceProvider({ getSources() { draftQueries.push(true); return Promise.resolve([source('window:42:0')]); } });
  const oldDraft = draftProvider.prewarm('42', 'draft-1');
  const replacementDraft = draftProvider.prewarm('42', 'draft-2');
  assert.notEqual(replacementDraft, oldDraft, 'A replacement draft never reuses the previous draft’s window snapshot.');
  assert.equal(draftQueries.length, 2);
  assert.equal(draftProvider.list('42'), replacementDraft);
  await replacementDraft;

  console.log('Capture source provider tests passed: thumbnail-free dock queries, source pre-warming, retries, and modal thumbnails.');
})().catch((error) => { console.error(error); process.exitCode = 1; });
