const assert = require('node:assert/strict');
const { EventEmitter } = require('node:events');
const path = require('node:path');
const { Worker } = require('node:worker_threads');
const { LiveGameBridge } = require('../electron/live-game-bridge.cjs');

class FakeWorker extends EventEmitter {
  constructor() { super(); this.messages = []; this.terminated = false; }
  postMessage(message) { this.messages.push(message); }
  terminate() { this.terminated = true; return Promise.resolve(0); }
}

async function runningBridge() {
  const worker = new FakeWorker();
  const bridge = new LiveGameBridge({ workerFactory: () => worker, logger: { error() {} } });
  const enabling = bridge.setEnabled(true);
  worker.emit('message', { id: worker.messages[0].id, ok: true, result: true });
  await enabling;
  return { bridge, worker };
}

(async () => {
  const disabled = await runningBridge();
  const confirmation = disabled.bridge.confirmApply({ pid: 42, executablePath: 'C:\\fixture\\ck3.exe' }, '123e4567-e89b-42d3-a456-426614174000');
  await disabled.bridge.setEnabled(false);
  await assert.rejects(confirmation, /interrupted during a write.*unconfirmed/);
  assert.equal(disabled.worker.terminated, true);

  const detecting = await runningBridge();
  const detection = detecting.bridge.detect({ pid: 42, executablePath: 'C:\\fixture\\ck3.exe' });
  const detectRequest = detecting.worker.messages.find((message) => message.action === 'detect');
  assert.ok(detectRequest, 'Detect is sent through the worker bridge.');
  assert.equal(detectRequest.resumed, false);
  detecting.worker.emit('message', { id: detectRequest.id, ok: true, result: { target: { id: 1, name: 'Aella' }, raw: Buffer.alloc(80) } });
  assert.deepEqual(await detection, { target: { id: 1, name: 'Aella', nameIsKey: true } }, 'Detection returns only the sanitized target.');
  const resuming = detecting.bridge.detect({ pid: 42, executablePath: 'C:\\fixture\\ck3.exe' }, true);
  const resumeRequest = detecting.worker.messages.at(-1);
  assert.deepEqual([resumeRequest.action, resumeRequest.resumed], ['detect', true], 'The worker learns that the user returned to CK3.');
  detecting.worker.emit('message', { id: resumeRequest.id, ok: true, result: { target: { id: 1, name: 'Aella' } } });
  await resuming;
  await detecting.bridge.close();

  /* A first search of CK3's memory can take minutes. Choosing another gallery character in
     that time cancels only a prepared apply. */
  const searching = await runningBridge();
  const search = searching.bridge.detect({ pid: 42, executablePath: 'C:\\fixture\\ck3.exe' });
  let cancelled = null;
  void searching.bridge.cancel().then((result) => { cancelled = result; }, (error) => { cancelled = error; });
  await new Promise((resolve) => setImmediate(resolve));
  /* Checked without awaiting it: a pending cancel would let this process exit successfully. */
  assert.equal(cancelled, true, 'Cancelling does not wait for a busy worker.');
  assert.deepEqual(searching.worker.messages.map((message) => message.action), ['set-enabled', 'detect', 'cancel']);
  assert.deepEqual([...searching.bridge.pending.values()].map((request) => request.action), ['detect'], 'No cancel timeout is left that could stop the running search.');
  searching.worker.emit('message', { id: undefined, ok: true, result: true });
  const searchRequest = searching.worker.messages.find((message) => message.action === 'detect');
  searching.worker.emit('message', { id: searchRequest.id, ok: true, result: { target: { id: 1, name: 'Aella' } } });
  assert.equal((await search).target.id, 1, 'The search finishes normally.');
  assert.equal(searching.worker.terminated, false);
  await searching.bridge.close();
  assert.equal(await searching.bridge.cancel(), true, 'Without a worker there is nothing to cancel.');

  /* The same with the real worker thread and its queue. Only the game access is replaced. */
  const enginePath = path.join(__dirname, '..', 'electron', 'live-game-engine.cjs');
  const threaded = new LiveGameBridge({
    logger: { error() {} },
    workerFactory: (filename, settings) => new Worker(`
      const { LiveGameEngine } = require(${JSON.stringify(enginePath)});
      LiveGameEngine.prototype.detect = async (_game, resumed) => {
        await new Promise((resolve) => setTimeout(resolve, 100));
        return { target: { id: 1, name: resumed ? 'at once' : 'with waits' } };
      };
      require(${JSON.stringify(filename)});`, { ...settings, eval: true }),
  });
  try {
    assert.equal(await threaded.setEnabled(true), true);
    const { worker } = threaded;
    const resumedSearch = threaded.detect({ pid: 42, executablePath: 'C:\\fixture\\ck3.exe' }, true);
    assert.equal(await threaded.cancel(), true);
    assert.equal((await resumedSearch).target.name, 'at once', 'A real worker finishes the search and knows that the user returned to CK3.');
    assert.equal((await threaded.detect({ pid: 42, executablePath: 'C:\\fixture\\ck3.exe' })).target.name, 'with waits');
    assert.equal(threaded.worker, worker, 'The worker, and with it any Undo, survives the cancellation.');
  } finally { await threaded.close(); }

  const crashed = await runningBridge();
  const undo = crashed.bridge.undo({ pid: 42, executablePath: 'C:\\fixture\\ck3.exe' });
  crashed.worker.emit('error', new Error('Synthetic worker crash'));
  await assert.rejects(undo, /interrupted during a write.*unconfirmed/);
  assert.equal(crashed.worker.terminated, true);
  await crashed.bridge.close();

  const interruptedRead = await runningBridge();
  const importing = interruptedRead.bridge.import({ pid: 42, executablePath: 'C:\\fixture\\ck3.exe' });
  interruptedRead.worker.emit('error', new Error('Synthetic read interruption'));
  await assert.rejects(importing, /interrupted before the action completed/);
  await interruptedRead.bridge.close();

  const timedOut = await runningBridge();
  const timeoutAssertion = assert.rejects(timedOut.bridge.request('confirm-apply', { game: { pid: 42, executablePath: 'C:\\fixture\\ck3.exe' }, token: '123e4567-e89b-42d3-a456-426614174000' }, 5), /stopped responding during a write.*unconfirmed/);
  /* The bridge deliberately unreferences its request timers. Keep this test process alive
     long enough to prove the timeout branch instead of letting Node exit successfully early. */
  await new Promise((resolve) => setTimeout(resolve, 25));
  await timeoutAssertion;
  assert.equal(timedOut.worker.terminated, true);
  await timedOut.bridge.close();

  const replacementWorkers = [];
  const restarted = new LiveGameBridge({ workerFactory: () => { const worker = new FakeWorker(); replacementWorkers.push(worker); return worker; }, logger: { error() {} } });
  let afterRestart;
  try {
    const initialEnable = restarted.setEnabled(true);
    replacementWorkers[0].emit('message', { id: replacementWorkers[0].messages[0].id, ok: true, result: true });
    await initialEnable;
    restarted.worker.emit('error', new Error('Synthetic unexpected worker exit'));
    afterRestart = restarted.import({ pid: 1073741822, executablePath: 'C:\\fixture\\ck3.exe' });
    assert.equal(replacementWorkers.length, 2);
    assert.deepEqual(replacementWorkers[1].messages.map((message) => message.action), ['set-enabled'], 'A replacement worker must be enabled before Import is queued.');
    replacementWorkers[1].emit('message', { id: replacementWorkers[1].messages[0].id, ok: true, result: true });
    await new Promise((resolve) => setImmediate(resolve));
    assert.deepEqual(replacementWorkers[1].messages.map((message) => message.action), ['set-enabled', 'import']);
    replacementWorkers[1].emit('message', { id: replacementWorkers[1].messages[1].id, ok: true, result: { dna: 'genes={}', target: { id: 1, name: 'Aella' }, geneCount: 24 } });
    assert.equal((await afterRestart).target.name, 'Aella');
  } finally {
    const settling = afterRestart ? afterRestart.catch(() => {}) : null;
    await restarted.close();
    await settling;
  }

  const workers = [];
  const racing = new LiveGameBridge({ workerFactory: () => { const worker = new FakeWorker(); workers.push(worker); return worker; }, logger: { error() {} } });
  const keepAlive = setInterval(() => {}, 1000);
  const firstEnable = racing.setEnabled(true);
  let secondEnable;
  try {
    await racing.setEnabled(false);
    secondEnable = racing.setEnabled(true);
    assert.equal(await firstEnable, false, 'An older enable completes as stale instead of failing the newer choice.');
    assert.equal(workers.length, 2);
    workers[1].emit('message', { id: workers[1].messages[0].id, ok: true, result: true });
    assert.equal(await secondEnable, true);
    assert.equal(racing.worker, workers[1], 'A stale enable failure cannot terminate the replacement worker.');
    assert.equal(racing.enabled, true);
  } finally {
    await racing.close();
    await Promise.allSettled([firstEnable, secondEnable].filter(Boolean));
    clearInterval(keepAlive);
  }
  console.log('Live game bridge tests passed: interrupted writes, retryable read failures, cancellation during a search, bounded timeouts, and stale enable isolation.');
})().catch((error) => { console.error(error); process.exitCode = 1; });
