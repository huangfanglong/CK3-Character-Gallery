const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { Ck3LayoutResolver } = require('../electron/live-game-resolver.cjs');
const { LiveGameEngine } = require('../electron/live-game-engine.cjs');
const { decodeX64 } = require('../electron/x64-decoder.cjs');
const { sanitizeResult } = require('../electron/live-game-bridge.cjs');
const { liveFixture, BASE, RVA } = require('./live-game-fixture.cjs');

function decoded(bytes) { return decodeX64(Buffer.from(bytes)); }
assert.equal(decoded([0x41, 0x8b, 0x40, 0x18]).operands[0].name, 'eax');
assert.equal(decoded([0x41, 0x8b, 0x40, 0x18]).operands[1].displacement, 0x18);
assert.equal(decoded([0x81, 0xe9, 0x78, 0x56, 0x34, 0x12]).mnemonic, 'sub');
assert.equal(decoded([0x0f, 0x84, 0x10, 0, 0, 0]).target, 0x16);
assert.equal(decoded([0x48, 0x8d, 0x81, 0x60, 1, 0, 0]).operands[1].displacement, 0x160);
assert.throws(() => decoded([0x62]), /Unsupported/);
assert.equal(decoded([0x32, 0xc0]).mnemonic, 'xor');
assert.equal(decoded([0x32, 0xc0]).operands[0].name, 'al');
assert.equal(decoded([0x38, 0xd8]).mnemonic, 'cmp');
assert.deepEqual(decoded([0x38, 0xd8]).operands.map((operand) => operand.name), ['al', 'bl']);
assert.equal(decoded([0x3c, 0x12]).operands[0].name, 'al');
assert.equal(decoded([0xa8, 0x12]).operands[0].name, 'al');
for (const bytes of [
  [0x66, 0x81, 0xc0, 0x34, 0x12],
  [0x66, 0xf7, 0xc0, 0x34, 0x12],
  [0x66, 0xc7, 0xc0, 0x34, 0x12],
  [0x66, 0x05, 0x34, 0x12],
  [0x66, 0xa9, 0x34, 0x12],
  [0x66, 0x68, 0x34, 0x12],
]) {
  const instruction = decoded([...bytes, 0x90]);
  assert.equal(instruction.size, bytes.length, `16-bit immediate size for ${bytes.map((byte) => byte.toString(16)).join(' ')}`);
  assert.equal(instruction.operands.at(-1).value, 0x1234);
  assert.equal(decodeX64(Buffer.from([...bytes, 0x90]), instruction.size).mnemonic, 'nop', 'The following instruction starts at the correct boundary.');
}
assert.equal(decoded([0x66, 0xa9, 0x34, 0x12]).operands[0].name, 'ax');
assert.equal(decoded([0xc7, 0xc0, 0x78, 0x56, 0x34, 0x12]).size, 6, '32-bit immediate behavior is unchanged.');
assert.equal(decoded([0x48, 0xc7, 0xc0, 0x78, 0x56, 0x34, 0x12]).size, 7, 'REX.W keeps a 32-bit immediate.');

(async () => {
  const fixture = liveFixture();
  const fixtureReads = [];
  const resolver = new Ck3LayoutResolver(fixture.pe.buffer, BASE, (address, size) => {
    fixtureReads.push({ address, size });
    return fixture.process.read(fixture.process.open(1, 'fixture', false).handle, address, size);
  });
  const layout = await resolver.resolve();
  assert.equal(layout.windowVtableRva, fixture.pe.vtables.window);
  assert.equal((await resolver.vtables('.?AVCCharacterWindow@@')).length, 2);
  assert.equal(await resolver.rttiNameForVtable(BASE + BigInt(fixture.pe.vtables.windowSecondary)), '.?AVCCharacterWindow@@');
  assert.deepEqual(layout.idOffsets, [0xc8, 0xf8]);
  assert.equal(layout.dnaOffset, 0x160);
  assert.equal(await resolver.keywordToken('dna'), 0x500);
  const staticReadStart = fixtureReads.length;
  assert.equal(await resolver.findStatic('.?AVCInGameInterfaceIdler@@'), RVA.data);
  const staticReads = fixtureReads.slice(staticReadStart);
  assert.ok(staticReads.some((read) => read.size === 0x1000), 'Static discovery validates candidates by memory page.');
  assert.equal(staticReads.some((read) => read.address === fixture.process.objects.idler && read.size === 8), false, 'Static discovery must not issue one tiny read per candidate.');
  assert.equal(await resolver.findStatic('.?AV?$TPdxRefDatabase@VCCharacter@@$07@@'), RVA.data + 8);
  const ambiguous = liveFixture();
  ambiguous.pe.buffer.writeBigUInt64LE(0x5000000n, 0x7400 + 0x20);
  const ambiguousResolver = new Ck3LayoutResolver(ambiguous.pe.buffer, BASE, (address, size) => ambiguous.process.read(ambiguous.process.open(1, 'fixture', false).handle, address, size));
  await assert.rejects(ambiguousResolver.findStatic('.?AVCInGameInterfaceIdler@@'), /ambiguous/);
  const noDna = liveFixture();
  noDna.pe.buffer.writeUInt32LE(0x501, 0x1400 + 0x2000 + 10 * 16);
  const unresolved = new Ck3LayoutResolver(noDna.pe.buffer, BASE, (address, size) => noDna.process.read(noDna.process.open(1, 'fixture', false).handle, address, size));
  await assert.rejects(unresolved.resolve(), /DNA field|save token/);

  fixture.process.closeAll();
  const accessCountBeforeDisabled = fixture.process.openCalls.length;
  const engine = new LiveGameEngine({ process: fixture.process, readFile: async () => fixture.pe.buffer, now: () => 10_000 });
  engine.loadCatalog = async () => fixture.catalog;
  await assert.rejects(engine.import(fixture.game), /turned off/);
  assert.equal(fixture.process.openCalls.length, accessCountBeforeDisabled, 'Disabled Live Game Link performs no process access.');
  await engine.setEnabled(true);
  assert.equal(fixture.process.openCalls.length, accessCountBeforeDisabled, 'Opt-in alone does not access a game process.');
  const imported = await engine.import(fixture.game);
  assert.match(imported.dna, /ruler_designer_live=/);
  assert.match(imported.dna, /gene_shape_19=/);
  assert.equal(imported.target.name, 'Aella');
  assert.equal(imported.target.id, 1);
  assert.equal(imported.dna.includes(fixture.process.dna().toString('base64')), false);
  assert.equal(fixture.process.handles.size, 0);
  assert.deepEqual(fixture.process.openCalls.slice(accessCountBeforeDisabled).map((call) => call.write), [false, false], 'Discovery opens read-only handles.');
  const detected = await engine.detect(fixture.game);
  fixture.process.pointer(fixture.process.objects.handler, 0x38, fixture.process.objects.window);
  assert.equal((await engine.detect(fixture.game)).target.id, 1, 'Repeated references to the same window resolve without heap discovery.');
  assert.deepEqual(detected.target, { id: 1, name: 'Aella', nameIsKey: true });
  assert.equal(fixture.process.openCalls.at(-1).write, false, 'Target detection uses a read-only handle.');
  assert.equal(fixture.process.handles.size, 0, 'Detection closes its process handle.');
  const sessionBase = engine.session.base;
  engine.session.base = BASE + 1n;
  for (let attempt = 0; attempt < 3; attempt += 1) await assert.rejects(engine.detect(fixture.game), /executable image changed/);
  assert.equal(fixture.process.handles.size, 0, 'Every refused executable-image check closes its process handle.');
  engine.session.base = sessionBase;
  await assert.rejects(engine.withProcess(false, async () => { throw new Error('Callback failure fixture'); }), /Callback failure fixture/);
  assert.equal(fixture.process.handles.size, 0, 'A callback failure also closes its process handle.');
  assert.deepEqual(sanitizeResult('detect', { target: { id: 1, name: 'Aella' }, raw: fixture.process.dna() }), { target: { id: 1, name: 'Aella', nameIsKey: true } }, 'Detection exposes identity without exposing raw DNA.');

  const reloaded = liveFixture();
  const readReloaded = reloaded.process.read.bind(reloaded.process);
  // ReadProcessMemory returns a snapshot, unlike the fixture's shared Buffer views.
  reloaded.process.read = async (...args) => Buffer.from(await readReloaded(...args));
  const reloadedEngine = new LiveGameEngine({ process: reloaded.process, readFile: async () => reloaded.pe.buffer });
  reloadedEngine.loadCatalog = async () => reloaded.catalog;
  await reloadedEngine.setEnabled(true);
  assert.equal((await reloadedEngine.detect(reloaded.game)).target.id, 1);
  const { idler, database } = reloaded.process.objects;
  const singletonSlots = BASE + BigInt(RVA.data);
  for (const [offset, oldAddress, newAddress] of [[0, idler, 0x5700000n], [8, database, 0x5800000n]]) {
    reloaded.process.add(newAddress, Buffer.from(reloaded.process.memory.find((entry) => entry.address === oldAddress).data));
    reloaded.process.pointer(oldAddress, 0, 0);
    reloaded.process.pointer(singletonSlots, offset, newAddress);
  }
  assert.equal((await reloadedEngine.detect(reloaded.game)).target.id, 1, 'Detection follows replaced CK3 objects without restarting Live Game Link.');
  reloaded.process.pointer(singletonSlots, 8, 0);
  reloaded.process.pointer(singletonSlots, 0x40, 0x5800000n);
  assert.equal((await reloadedEngine.detect(reloaded.game)).target.id, 1, 'A stale singleton slot is rediscovered from current CK3 memory.');
  assert.equal(reloaded.process.writeCalls.length, 0);
  await reloadedEngine.setEnabled(false);

  const candidateIds = liveFixture();
  const candidateEngine = new LiveGameEngine({ process: candidateIds.process, readFile: async () => candidateIds.pe.buffer });
  candidateEngine.loadCatalog = async () => candidateIds.catalog;
  await candidateEngine.setEnabled(true);
  candidateIds.process.patch(candidateIds.process.objects.window, 0xf8, 1, 4);
  assert.equal((await candidateEngine.import(candidateIds.game)).target.id, 1, 'Duplicate fields agreeing on one verified character are safe.');
  const secondCharacter = 0x5700000n;
  candidateIds.process.add(secondCharacter, Buffer.alloc(0x1000));
  candidateIds.process.pointer(secondCharacter, 0, BASE + BigInt(candidateIds.pe.vtables.character));
  candidateIds.process.patch(secondCharacter, 0x18, 2, 4);
  candidateIds.process.pointer(candidateIds.process.objects.slots, 2 * 16 + 8, secondCharacter);
  candidateIds.process.patch(candidateIds.process.objects.window, 0xf8, 2, 4);
  await assert.rejects(candidateEngine.import(candidateIds.game), /more than one possible selected character/);
  assert.equal(candidateIds.process.writeCalls.length, 0, 'Ambiguous and duplicate selection tests are read-only.');
  candidateIds.process.patch(candidateIds.process.objects.window, 0xc8, 0, 4);
  candidateIds.process.patch(candidateIds.process.objects.window, 0xf8, 0, 4);
  await assert.rejects(candidateEngine.import(candidateIds.game), /identity can be verified/);
  await candidateEngine.setEnabled(false);

  const mappedTail = liveFixture();
  const dataHeader = 0x98 + 0xf0 + 2 * 40;
  mappedTail.pe.buffer.writeUInt32LE(0x1000, dataHeader + 8);
  mappedTail.pe.buffer.writeUInt32LE(0xb00, dataHeader + 16);
  const runtimeData = Buffer.alloc(0x1000);
  const dataMemory = mappedTail.process.memory.find((entry) => entry.address === BASE + BigInt(RVA.data));
  dataMemory.data.copy(runtimeData, 0, 0, 0xb00);
  runtimeData.writeBigUInt64LE(0n, 0);
  runtimeData.writeBigUInt64LE(mappedTail.process.objects.idler, 0xe00);
  dataMemory.data = runtimeData;
  const tailResolver = new Ck3LayoutResolver(mappedTail.pe.buffer, BASE, (address, size) => {
    const opened = mappedTail.process.open(1, 'fixture', false);
    return mappedTail.process.read(opened.handle, address, size);
  });
  assert.equal(await tailResolver.findStatic('.?AVCInGameInterfaceIdler@@'), RVA.data + 0xe00, 'Singleton discovery includes the zero-initialized mapped tail.');
  assert.equal(await tailResolver.pointerRva(RVA.data + 0xe00), mappedTail.process.objects.idler, 'Pointer reads cross the file-backed boundary safely.');
  assert.equal((await tailResolver.resolve()).windowVtableRva, mappedTail.pe.vtables.window);

  const heap = liveFixture();
  heap.process.patch(BASE + BigInt(RVA.data), 0, 0, 8);
  const heapWindows = [heap.process.objects.window];
  heap.process.findVtableInstances = async (_handle, addresses) => new Map([
    [addresses[0].toString(16), heapWindows],
    [addresses[1].toString(16), [heap.process.objects.database]],
  ]);
  const heapEngine = new LiveGameEngine({ process: heap.process, readFile: async () => heap.pe.buffer });
  heapEngine.loadCatalog = async () => heap.catalog;
  await heapEngine.setEnabled(true);
  assert.equal((await heapEngine.import(heap.game)).target.id, 1, 'A fully validated heap fallback can recover the live window.');
  const staleWindow = 0x5700000n;
  heap.process.add(staleWindow, Buffer.alloc(0x1000));
  heap.process.pointer(staleWindow, 0, BASE + BigInt(heap.pe.vtables.window));
  heapWindows.push(staleWindow);
  assert.equal((await heapEngine.import(heap.game)).target.id, 1, 'A stale vtable candidate without a valid visible identity is ignored.');
  const secondWindow = 0x5800000n;
  const secondGui = 0x5900000n;
  heap.process.add(secondWindow, Buffer.alloc(0x1000));
  heap.process.add(secondGui, Buffer.alloc(0x1000));
  heap.process.pointer(secondWindow, 0, BASE + BigInt(heap.pe.vtables.window));
  heap.process.pointer(secondWindow, 0x60, secondGui);
  heap.process.patch(secondWindow, 0xc8, 1, 4);
  heap.process.pointer(secondGui, 0, BASE + BigInt(heap.pe.vtables.gui));
  heap.process.memory.find((entry) => entry.address === secondGui).data.writeFloatLE(1, 0x108);
  heapWindows.push(secondWindow);
  await assert.rejects(heapEngine.import(heap.game), /more than one possible selected character/);
  assert.equal(heap.process.writeCalls.length, 0, 'Mapped-tail and heap-fallback verification are read-only.');
  await heapEngine.setEnabled(false);

  const recoveredHeap = liveFixture();
  recoveredHeap.process.patch(BASE + BigInt(RVA.data), 0, 0, 8);
  let recoveredWindows = [recoveredHeap.process.objects.window];
  let heapScans = 0;
  recoveredHeap.process.findVtableInstances = async (_handle, addresses) => {
    heapScans += 1;
    return new Map([
      [addresses[0].toString(16), recoveredWindows],
      [addresses[1].toString(16), [recoveredHeap.process.objects.database]],
    ]);
  };
  let now = 10_000;
  const recoveredEngine = new LiveGameEngine({ process: recoveredHeap.process, readFile: async () => recoveredHeap.pe.buffer, now: () => now });
  recoveredEngine.loadCatalog = async () => recoveredHeap.catalog;
  await recoveredEngine.setEnabled(true);
  assert.equal((await recoveredEngine.import(recoveredHeap.game)).target.id, 1);
  recoveredHeap.process.pointer(recoveredHeap.process.objects.window, 0, 0);
  const replacementWindow = 0x5a00000n;
  const replacementGui = 0x5b00000n;
  recoveredHeap.process.add(replacementWindow, Buffer.alloc(0x1000));
  recoveredHeap.process.add(replacementGui, Buffer.alloc(0x1000));
  recoveredHeap.process.pointer(replacementWindow, 0, BASE + BigInt(recoveredHeap.pe.vtables.window));
  recoveredHeap.process.pointer(replacementWindow, 0x60, replacementGui);
  recoveredHeap.process.patch(replacementWindow, 0xc8, 1, 4);
  recoveredHeap.process.pointer(replacementGui, 0, BASE + BigInt(recoveredHeap.pe.vtables.gui));
  recoveredHeap.process.memory.find((entry) => entry.address === replacementGui).data.writeFloatLE(1, 0x108);
  recoveredWindows = [replacementWindow];
  assert.equal((await recoveredEngine.import(recoveredHeap.game)).target.id, 1, 'A stale cached heap object triggers one fresh scan instead of disabling later imports.');
  assert.equal(heapScans, 2);
  const guiMemory = recoveredHeap.process.memory.find((entry) => entry.address === replacementGui).data;
  guiMemory.writeFloatLE(0, 0x108);
  for (let poll = 0; poll < 29; poll += 1) {
    now += 1000;
    await assert.rejects(recoveredEngine.detect(recoveredHeap.game), /character window is closed/);
  }
  assert.equal(heapScans, 2, 'Idle polling rechecks live candidates without repeatedly scanning the entire heap.');
  now += 1000;
  await assert.rejects(recoveredEngine.detect(recoveredHeap.game), /character window is closed/);
  assert.equal(heapScans, 3, 'Background discovery can refresh stale candidates after the cooldown.');
  guiMemory.writeFloatLE(1, 0x108);
  assert.equal((await recoveredEngine.detect(recoveredHeap.game)).target.id, 1, 'Reopening the same window restores detection on the next poll.');
  assert.equal(heapScans, 3);
  assert.equal(recoveredHeap.process.writeCalls.length, 0);
  await recoveredEngine.setEnabled(false);

  /* Recent builds have no module-global pointers. Looking for them reads all of .data, so
     the one-second poll must not repeat a search that already failed. */
  const pointerless = liveFixture();
  const { idler: savedIdler, database: savedDatabase } = pointerless.process.objects;
  const pointerSlots = BASE + BigInt(RVA.data);
  const clearPointers = () => { pointerless.process.patch(pointerSlots, 0, 0, 8); pointerless.process.patch(pointerSlots, 8, 0, 8); };
  clearPointers();
  let onHeap = true;
  pointerless.process.findVtableInstances = async (_handle, addresses) => new Map([
    [addresses[0].toString(16), onHeap ? [pointerless.process.objects.window] : []],
    [addresses[1].toString(16), onHeap ? [savedDatabase] : []],
  ]);
  let staticSearches = 0;
  let pollTime = 10_000;
  const countingResolver = (executable, base, read) => {
    const counted = new Ck3LayoutResolver(executable, base, read);
    const findStatic = counted.findStatic.bind(counted);
    counted.findStatic = (className) => { staticSearches += 1; return findStatic(className); };
    return counted;
  };
  const pointerlessEngine = new LiveGameEngine({ process: pointerless.process, readFile: async () => pointerless.pe.buffer, resolverFactory: countingResolver, now: () => pollTime });
  pointerlessEngine.loadCatalog = async () => pointerless.catalog;
  await pointerlessEngine.setEnabled(true);
  assert.equal((await pointerlessEngine.detect(pointerless.game)).target.id, 1);
  assert.equal(staticSearches, 2, 'The first poll looks for both static objects once.');
  for (let poll = 0; poll < 60; poll += 1) { pollTime += 1000; assert.equal((await pointerlessEngine.detect(pointerless.game)).target.id, 1); }
  assert.equal(staticSearches, 2, 'Later polls use the objects already found on the heap.');
  assert.equal((await pointerlessEngine.import(pointerless.game)).target.id, 1);
  assert.equal(staticSearches, 2, 'Import uses them too instead of searching again.');
  await pointerlessEngine.setEnabled(false);

  /* In the main menu neither place has the objects yet. */
  onHeap = false;
  staticSearches = 0;
  await pointerlessEngine.setEnabled(true);
  for (let poll = 0; poll < 30; poll += 1) { pollTime += 1000; await assert.rejects(pointerlessEngine.detect(pointerless.game), /character database is unavailable/); }
  assert.ok(staticSearches <= 8, `Waiting for a save must not search every second (${staticSearches} searches in 30 polls).`);
  const restorePointers = () => { pointerless.process.pointer(pointerSlots, 0, savedIdler); pointerless.process.pointer(pointerSlots, 8, savedDatabase); };
  const pollsUntilFound = async () => {
    for (let polls = 1; polls < 60; polls += 1) {
      pollTime += 1000;
      if (await pointerlessEngine.detect(pointerless.game).then(() => true, () => false)) return polls;
    }
    return Infinity;
  };
  restorePointers();
  let polls = await pollsUntilFound();
  assert.ok(polls <= 5, `A loaded save is found within seconds (${polls} polls).`);
  await pointerlessEngine.setEnabled(false);

  /* After another save is loaded, the heap can still hold the old, closed window. It must not
     hide the new one until the long pause between heap searches is over. */
  const closedWindow = 0x5c00000n;
  const closedGui = 0x5d00000n;
  pointerless.process.add(closedWindow, Buffer.alloc(0x1000));
  pointerless.process.add(closedGui, Buffer.alloc(0x1000));
  pointerless.process.pointer(closedWindow, 0, BASE + BigInt(pointerless.pe.vtables.window));
  pointerless.process.pointer(closedWindow, 0x60, closedGui);
  pointerless.process.patch(closedWindow, 0xc8, 1, 4);
  pointerless.process.pointer(closedGui, 0, BASE + BigInt(pointerless.pe.vtables.gui));
  let heapSearches = 0;
  pointerless.process.findVtableInstances = async (_handle, addresses) => {
    heapSearches += 1;
    return new Map([[addresses[0].toString(16), [closedWindow]], [addresses[1].toString(16), [savedDatabase]]]);
  };
  for (const resumed of [false, true]) {
    clearPointers();
    staticSearches = 0;
    heapSearches = 0;
    await pointerlessEngine.setEnabled(true);
    for (let poll = 0; poll < 33; poll += 1) { await assert.rejects(pointerlessEngine.detect(pointerless.game), /character window is closed/); pollTime += 1000; }
    assert.equal(heapSearches, 2, 'A closed window repeats the slow heap search only after its long pause.');
    assert.ok(staticSearches <= 14, `A closed window must not repeat the static search every second (${staticSearches} searches in 33 polls).`);
    /* The next static search is 2 seconds away, the next heap search 27 seconds. */
    restorePointers();
    if (resumed) {
      assert.equal((await pointerlessEngine.detect(pointerless.game, true)).target.id, 1, 'Returning to CK3 finds the new window on the first poll.');
      assert.equal(heapSearches, 2);
    } else {
      polls = await pollsUntilFound();
      assert.ok(polls <= 5, `The new window is found within seconds (${polls} polls).`);
    }
    await pointerlessEngine.setEnabled(false);
  }
  assert.equal(pointerless.process.writeCalls.length, 0);

  /* Setup reads and hashes all of ck3.exe. A setup that cannot succeed must not do that on
     every poll. */
  const unsupported = liveFixture();
  let executableReads = 0;
  let setupTime = 10_000;
  let catalogError = new Error('A mod descriptor is missing.');
  const failingEngine = new LiveGameEngine({ process: unsupported.process, readFile: async () => { executableReads += 1; return unsupported.pe.buffer; }, now: () => setupTime });
  failingEngine.loadCatalog = async () => { if (catalogError) throw catalogError; return unsupported.catalog; };
  await failingEngine.setEnabled(true);
  const pollFor = async (seconds) => {
    const before = executableReads;
    for (let second = 0; second < seconds; second += 1) { await assert.rejects(failingEngine.detect(unsupported.game), /mod descriptor is missing/); setupTime += 1000; }
    return executableReads - before;
  };
  for (const pause of [5, 10, 20, 40, 60, 60, 60]) assert.equal(await pollFor(pause), 1, `A failing setup is tried once in ${pause} seconds. The pause grows to a minute and no further.`);
  let readsBefore = executableReads;
  await assert.rejects(failingEngine.detect(unsupported.game), /mod descriptor is missing/);
  assert.equal(await pollFor(30), 0, 'The minute is not over.');
  await assert.rejects(failingEngine.detect(unsupported.game, true), /mod descriptor is missing/);
  assert.equal(executableReads, readsBefore + 2, 'Returning to CK3 tries again at once.');
  assert.equal(await pollFor(5), 0);
  assert.equal(await pollFor(1), 1, 'It also starts with the shortest pause again.');
  readsBefore = executableReads;
  await assert.rejects(failingEngine.import(unsupported.game), /mod descriptor is missing/);
  assert.equal(executableReads, readsBefore + 1, 'An explicit import never waits.');
  readsBefore = executableReads;
  await assert.rejects(failingEngine.detect({ ...unsupported.game, pid: unsupported.game.pid + 1 }), /mod descriptor is missing/);
  assert.equal(executableReads, readsBefore + 1, 'A restarted CK3 is a fresh start.');
  await failingEngine.setEnabled(false);
  await failingEngine.setEnabled(true);
  readsBefore = executableReads;
  await assert.rejects(failingEngine.detect(unsupported.game), /mod descriptor is missing/);
  assert.equal(executableReads, readsBefore + 1, 'Turning the link off and on starts fresh.');
  catalogError = null;
  assert.equal((await failingEngine.import(unsupported.game)).target.id, 1);
  assert.equal((await failingEngine.detect(unsupported.game)).target.id, 1, 'Polling resumes as soon as setup succeeds.');
  assert.equal(unsupported.process.handles.size, 0);

  /* Most failures pass quickly, for example while a mod is being updated. */
  await failingEngine.setEnabled(false);
  await failingEngine.setEnabled(true);
  catalogError = new Error('A mod descriptor is missing.');
  await assert.rejects(failingEngine.detect(unsupported.game), /mod descriptor is missing/);
  catalogError = null;
  let secondsLost = 0;
  while (secondsLost < 60) {
    secondsLost += 1;
    setupTime += 1000;
    if (await failingEngine.detect(unsupported.game).then(() => true, () => false)) break;
  }
  assert.ok(secondsLost <= 5, `One temporary failure costs seconds, not half a minute (${secondsLost} s).`);
  await failingEngine.setEnabled(false);

  const selection = { id: 'card-1', name: 'Archived Aella', dna: imported.dna.replace('gene_shape_0={ "shape_pos" 103', 'gene_shape_0={ "shape_pos" 211'), modified: 5 };
  const original = fixture.process.dna();
  const prepared = await engine.prepareApply(fixture.game, selection);
  assert.equal(prepared.target.name, 'Aella');
  assert.equal(prepared.report.geneCount, 24);
  assert.equal('raw' in prepared && 'base64' in prepared, false);
  await engine.detect(fixture.game);
  const applied = await engine.confirmApply(fixture.game, prepared.token);
  assert.ok(applied.undoUntil > 10_000);
  assert.notDeepEqual(fixture.process.dna(), original);
  assert.equal(fixture.process.openCalls.at(-1).write, true);
  await engine.undoApply(fixture.game);
  assert.deepEqual(fixture.process.dna(), original);
  await assert.rejects(engine.undoApply(fixture.game), /expired/);

  const beforeIdenticalApply = fixture.process.dna();
  const beforeIdenticalWrites = fixture.process.writeCalls.length;
  const identical = await engine.prepareApply(fixture.game, { ...selection, dna: imported.dna });
  const identicalResult = await engine.confirmApply(fixture.game, identical.token);
  assert.ok(identicalResult.undoUntil > 10_000);
  assert.equal(fixture.process.writeCalls.length, beforeIdenticalWrites + 1, 'Identical DNA still follows the normal verified write path.');
  assert.deepEqual(fixture.process.dna(), beforeIdenticalApply);
  await engine.undoApply(fixture.game);
  assert.deepEqual(fixture.process.dna(), beforeIdenticalApply);

  const base64Dna = require('../electron/live-dna-codec.cjs').persistentDnaToRaw(selection.dna, fixture.catalog).raw.toString('base64');
  const base64Prepared = await engine.prepareApply(fixture.game, { id: 'clipboard', name: 'Base64 clipboard DNA', dna: base64Dna, modified: 0 });
  assert.match(base64Prepared.report.message, /positional genes.*game version and enabled mods/i);
  const beforeBase64Apply = fixture.process.dna();
  await engine.confirmApply(fixture.game, base64Prepared.token);
  assert.notDeepEqual(fixture.process.dna(), beforeBase64Apply, 'Base64 clipboard DNA reaches the same guarded fixture write path.');
  await engine.undoApply(fixture.game);
  assert.deepEqual(fixture.process.dna(), beforeBase64Apply, 'Base64 Apply supports the same verified rollback.');

  const partialPersistentDna = selection.dna
    .replace(/gene_shape_19=\{[^\n]+\}/, '')
    .replace('\n\t}', '\n\tretired_mod_gene={ "shape_pos" 1 "shape_pos" 1 }\n\t}');
  const partialPrepared = await engine.prepareApply(fixture.game, { ...selection, dna: partialPersistentDna });
  assert.match(partialPrepared.report.message, /23 supplied genes.*1 unknown gene was ignored.*1 missing gene retains/);
  const beforePartialApply = fixture.process.dna();
  await engine.confirmApply(fixture.game, partialPrepared.token);
  assert.notDeepEqual(fixture.process.dna(), beforePartialApply);
  const preservedIndex = fixture.catalog.genes.findIndex((gene) => gene.name === 'gene_shape_19');
  assert.deepEqual(fixture.process.dna().subarray(preservedIndex * 4, preservedIndex * 4 + 4), beforePartialApply.subarray(preservedIndex * 4, preservedIndex * 4 + 4), 'The live engine preserves genes missing from an older persistent record.');
  await engine.undoApply(fixture.game);
  assert.deepEqual(fixture.process.dna(), beforePartialApply);

  const legacyTemplateDna = selection.dna.replace('gene_shape_0={ "shape_pos"', 'gene_shape_0={ "retired_template"');
  const legacyPrepared = await engine.prepareApply(fixture.game, { ...selection, dna: legacyTemplateDna });
  assert.match(legacyPrepared.report.message, /1 unresolved template reference uses the selected character’s current template/);
  const beforeLegacyApply = fixture.process.dna();
  const legacyGeneIndex = fixture.catalog.genes.findIndex((gene) => gene.name === 'gene_shape_0');
  await engine.confirmApply(fixture.game, legacyPrepared.token);
  assert.equal(fixture.process.dna()[legacyGeneIndex * 4], beforeLegacyApply[legacyGeneIndex * 4], 'Live Apply retains the target template for an ambiguous retired name.');
  assert.equal(fixture.process.dna()[legacyGeneIndex * 4 + 1], 211, 'Live Apply still writes the archived scalar value.');
  await engine.undoApply(fixture.game);
  assert.deepEqual(fixture.process.dna(), beforeLegacyApply);

  const changedTarget = await engine.prepareApply(fixture.game, selection);
  fixture.process.patch(fixture.process.objects.window, 0xc8, 2, 4);
  const beforeRejectedWrite = fixture.process.writeCalls.length;
  await assert.rejects(engine.confirmApply(fixture.game, changedTarget.token), /character window|identity|character/i);
  assert.equal(fixture.process.writeCalls.length, beforeRejectedWrite, 'A target race is rejected before writing.');
  fixture.process.patch(fixture.process.objects.window, 0xc8, 1, 4);

  const changedDna = await engine.prepareApply(fixture.game, selection);
  fixture.process.patch(fixture.process.objects.dna, 0, Buffer.from([99]), 1);
  const originalChangedDna = fixture.process.dna();
  const writeCount = fixture.process.writeCalls.length;
  await assert.rejects(engine.confirmApply(fixture.game, changedDna.token), /changed after the preview/);
  assert.equal(fixture.process.writeCalls.length, writeCount);
  assert.deepEqual(fixture.process.dna(), originalChangedDna);

  const rollback = await engine.prepareApply(fixture.game, selection);
  const beforeRollback = fixture.process.dna();
  fixture.process.failNextWrite = true;
  await assert.rejects(engine.confirmApply(fixture.game, rollback.token), /original DNA was restored/);
  assert.deepEqual(fixture.process.dna(), beforeRollback, 'A partial write is rolled back and verified.');

  const sequential = liveFixture();
  let sequentialNow = 10_000;
  const sequentialEngine = new LiveGameEngine({ process: sequential.process, readFile: async () => sequential.pe.buffer, now: () => sequentialNow });
  sequentialEngine.loadCatalog = async () => sequential.catalog;
  await sequentialEngine.setEnabled(true);
  const sequentialImport = await sequentialEngine.import(sequential.game);
  const sequentialOriginal = sequential.process.dna();
  const firstDna = sequentialImport.dna.replace('gene_shape_0={ "shape_pos" 103', 'gene_shape_0={ "shape_pos" 211');
  const secondDna = sequentialImport.dna.replace('gene_shape_0={ "shape_pos" 103', 'gene_shape_0={ "shape_pos" 107');
  const firstPrepared = await sequentialEngine.prepareApply(sequential.game, { id: 'first', name: 'First DNA', dna: firstDna, modified: 1 });
  const firstApplied = await sequentialEngine.confirmApply(sequential.game, firstPrepared.token);
  const afterFirstApply = sequential.process.dna();
  sequentialNow += 1000;
  const secondPrepared = await sequentialEngine.prepareApply(sequential.game, { id: 'second', name: 'Second DNA', dna: secondDna, modified: 1 });
  const secondApplied = await sequentialEngine.confirmApply(sequential.game, secondPrepared.token);
  assert.equal(secondApplied.undoUntil - firstApplied.undoUntil, 1000, 'Each successful Apply starts a fresh Undo lifetime.');
  assert.notDeepEqual(sequential.process.dna(), afterFirstApply);
  await sequentialEngine.undoApply(sequential.game);
  assert.deepEqual(sequential.process.dna(), afterFirstApply, 'Undo restores only the state before the latest Apply.');
  assert.notDeepEqual(sequential.process.dna(), sequentialOriginal, 'The previous Apply snapshot is discarded.');
  await assert.rejects(sequentialEngine.undoApply(sequential.game), /expired/);
  await sequentialEngine.setEnabled(false);

  assert.deepEqual(sanitizeResult('prepare-apply', { token: '123e4567-e89b-42d3-a456-426614174000', target: { id: 1, name: 'Aella' }, report: { geneCount: 24, message: 'Safe' }, raw: original }), { token: '123e4567-e89b-42d3-a456-426614174000', target: { id: 1, name: 'Aella', nameIsKey: true }, report: { geneCount: 24, catalogHash: '', excluded: [], message: 'Safe' } });
  await engine.setEnabled(false);
  assert.equal(fixture.process.handles.size, 0);

  const cacheDirectory = fs.mkdtempSync(path.join(os.tmpdir(), 'ck3-live-layout-cache-'));
  const cachedFixture = liveFixture();
  const cachePath = path.join(cacheDirectory, 'live-layout-cache.json');
  let resolutions = 0;
  const cachedEngine = new LiveGameEngine({
    process: cachedFixture.process,
    cachePath,
    readFile: async (filename, encoding) => filename === cachedFixture.game.executablePath ? cachedFixture.pe.buffer : fs.promises.readFile(filename, encoding),
    resolverFactory: (executable, base, read) => {
      const resolver = new Ck3LayoutResolver(executable, base, read);
      const resolve = resolver.resolve.bind(resolver);
      resolver.resolve = async () => { resolutions += 1; return resolve(); };
      return resolver;
    },
  });
  cachedEngine.loadCatalog = async () => cachedFixture.catalog;
  try {
    await cachedEngine.setEnabled(true);
    await cachedEngine.import(cachedFixture.game);
    assert.equal(resolutions, 1);
    const cached = JSON.parse(fs.readFileSync(cachePath, 'utf8'));
    assert.equal(cached.layout.guiOffset, 0x60);
    assert.equal(cached.layout.opacityOffset, 0x108);
    const beforeCachedImport = cachedFixture.process.openCalls.length;
    await cachedEngine.import(cachedFixture.game);
    assert.equal(cachedFixture.process.openCalls.length, beforeCachedImport + 1, 'A cached session opens only its active operation handle.');
    assert.equal(cachedFixture.process.handles.size, 0, 'Cached resolver reads use the active handle, not the closed discovery handle.');
    cachedEngine.session = null;
    await cachedEngine.import(cachedFixture.game);
    assert.equal(resolutions, 1, 'An executable-keyed disk cache avoids repeating static layout discovery.');
    for (const [index, offset] of ['guiOffset', 'opacityOffset'].entries()) {
      fs.writeFileSync(cachePath, JSON.stringify({ ...cached, layout: { ...cached.layout, [offset]: -1 } }));
      cachedEngine.session = null;
      await cachedEngine.import(cachedFixture.game);
      assert.equal(resolutions, index + 2, `Malformed cached ${offset} must trigger full discovery.`);
      assert.equal(JSON.parse(fs.readFileSync(cachePath, 'utf8')).layout[offset], cached.layout[offset]);
    }
    assert.equal(cachedFixture.process.handles.size, 0);
  } finally {
    await cachedEngine.setEnabled(false);
    fs.rmSync(cacheDirectory, { recursive: true, force: true });
  }
  console.log('Live game engine tests passed: PE/RTTI and save-field discovery, no disabled access, target-race refusal, verified writes, rollback, guarded undo, sanitized results, quiet background polling, and safe cached sessions.');
})().catch((error) => { console.error(error); process.exitCode = 1; });
