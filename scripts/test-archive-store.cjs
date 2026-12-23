const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const os = require('node:os');
const path = require('node:path');
const { ensureArchive, saveArchive } = require('../electron/archive-store.cjs');

async function main() {
  const root = await fs.mkdtemp(path.join(os.tmpdir(), 'ck3-archive-store-'));
  try {
    const fresh = await ensureArchive(root);
    assert.deepEqual(fresh.galleries, [{ name: 'Default', characters: [] }]);
    assert.equal(fresh.warning, null);

    await fs.writeFile(path.join(root, 'galleries.json'), '{ broken archive');
    const recovered = await ensureArchive(root, { now: () => 123456 });
    assert.deepEqual(recovered.galleries, [{ name: 'Default', characters: [] }]);
    assert.match(recovered.warning, /recovery copy/);
    assert.equal(await fs.readFile(path.join(root, 'galleries.json.corrupt-123456'), 'utf8'), '{ broken archive');
    assert.deepEqual(JSON.parse(await fs.readFile(path.join(root, 'galleries.json'), 'utf8')), [{ name: 'Default', characters: [] }]);

    await fs.writeFile(path.join(root, 'galleries.json'), JSON.stringify({ invalid: true }));
    const invalidRoot = await ensureArchive(root, { now: () => 123457 });
    assert.deepEqual(invalidRoot.galleries, [{ name: 'Default', characters: [] }]);

    const invalidShape = [{ name: 'Default', records: [] }];
    await fs.writeFile(path.join(root, 'galleries.json'), JSON.stringify(invalidShape));
    const invalidCollections = await ensureArchive(root, { now: () => 123458 });
    assert.deepEqual(invalidCollections.galleries, [{ name: 'Default', characters: [] }]);
    assert.match(invalidCollections.warning, /recovery copy/);
    assert.deepEqual(JSON.parse(await fs.readFile(path.join(root, 'galleries.json.corrupt-123458'), 'utf8')), invalidShape);
    assert.deepEqual(JSON.parse(await fs.readFile(path.join(root, 'galleries.json'), 'utf8')), [{ name: 'Default', characters: [] }]);
    await assert.rejects(saveArchive(root, invalidShape), /valid collections/);
    await assert.rejects(saveArchive(root, [{ name: 'Broken character', characters: [{}] }]), /valid collections/);

    const archiveFile = path.join(root, 'galleries.json');
    const intact = { id: 'intact', name: 'Kept', dna: 'dna', images: [] };
    const damagedText = JSON.stringify([
      { name: 'Court', theme: 'kept too', characters: [intact, { id: 'nameless' }, null, { id: '', name: 'No id' }, { id: 'number', name: 'DNA is no text', dna: 5 }, { id: 'draft', name: 'No DNA', dna: null }] },
      { name: 'No records' },
      { name: 'Empty', characters: [] },
    ]);
    const usable = [{ name: 'Court', theme: 'kept too', characters: [intact, { id: 'draft', name: 'No DNA', dna: null }] }, { name: 'Empty', characters: [] }];
    await fs.writeFile(archiveFile, damagedText);
    const salvaged = await ensureArchive(root, { now: () => 123459 });
    assert.deepEqual(salvaged.galleries, usable, 'Damaged entries must not hide the intact ones.');
    assert.equal(salvaged.warning, '5 damaged entries could not be loaded. A recovery copy of the original archive was saved as galleries.json.corrupt-123459.');
    assert.equal(salvaged.recoveryFile, `${archiveFile}.corrupt-123459`);
    assert.equal(await fs.readFile(salvaged.recoveryFile, 'utf8'), damagedText, 'The recovery copy is the untouched original.');
    assert.deepEqual(JSON.parse(await fs.readFile(archiveFile, 'utf8')), usable);
    const reopened = await ensureArchive(root, { now: () => 123460 });
    assert.deepEqual([reopened.galleries, reopened.warning, reopened.recoveryFile], [usable, null, null], 'The cleaned archive opens without another warning.');

    await fs.writeFile(archiveFile, damagedText);
    await fs.mkdir(`${archiveFile}.corrupt-123461`);
    await assert.rejects(ensureArchive(root, { now: () => 123461 }));
    assert.equal(await fs.readFile(archiveFile, 'utf8'), damagedText, 'Damaged entries are never dropped without a recovery copy.');

    await fs.writeFile(archiveFile, JSON.stringify([{ name: 'L'.repeat(121), characters: [intact, { id: 'nameless' }, { id: 'odd', name: 'Odd title', title: {} }] }]));
    const both = await ensureArchive(root, { now: () => 123462 });
    assert.equal(both.warning, '1 damaged entry could not be loaded. 1 character was loaded without its damaged values. A recovery copy of the original archive was saved as galleries.json.corrupt-123462. Collection names longer than 120 characters were shortened on load.');
    assert.equal(both.galleries[0].name.length, 120);

    /* Copying an entry by hand leaves two records with one ID, and deleting one removed both. */
    const twins = [
      { name: 'Court', characters: [{ id: 'twin', name: 'First' }, { id: 'twin', name: 'Second' }] },
      { name: 'Other', characters: [{ id: 'twin', name: 'Third' }, { id: 'single', name: 'Fourth' }] },
    ];
    await fs.writeFile(archiveFile, JSON.stringify(twins));
    const separated = await ensureArchive(root);
    const records = separated.galleries.flatMap((gallery) => gallery.characters);
    assert.deepEqual(records.map((character) => character.name), ['First', 'Second', 'Third', 'Fourth']);
    assert.equal(new Set(records.map((character) => character.id)).size, 4, 'Every record has its own ID.');
    assert.deepEqual([records[0].id, records[3].id], ['twin', 'single'], 'The first record keeps the shared ID, and other IDs stay.');
    assert.deepEqual([separated.warning, separated.recoveryFile], [null, null]);
    assert.deepEqual((await ensureArchive(root)).galleries, separated.galleries, 'A favorite must still find its separated record after a restart.');

    /* A folder in place of the temporary file makes the write fail. */
    await fs.writeFile(archiveFile, JSON.stringify(twins));
    await fs.mkdir(`${archiveFile}.tmp`);
    const report = console.error;
    console.error = () => {};
    const unwritable = await ensureArchive(root).finally(() => { console.error = report; });
    await fs.rmdir(`${archiveFile}.tmp`);
    assert.equal(new Set(unwritable.galleries.flatMap((gallery) => gallery.characters.map((character) => character.id))).size, 4, 'The gallery opens even if the repair cannot be saved yet.');
    assert.deepEqual(JSON.parse(await fs.readFile(archiveFile, 'utf8')), twins);

    /* The imports of versions 1 and 2 accepted a name twice. Only the first of the two could be opened. */
    const named = (...names) => names.map((name, index) => ({ name, characters: [{ id: `owner-${index}`, name: `Owner ${index}` }] }));
    await fs.writeFile(archiveFile, JSON.stringify(named('Same', 'Same', 'Same (2)', 'same', 'Same')));
    const renamed = await ensureArchive(root);
    assert.deepEqual(renamed.galleries, named('Same', 'Same (3)', 'Same (2)', 'same', 'Same (4)'), 'Only a name used before changes, and never to one that is taken.');
    assert.equal(renamed.warning, 'Some collections had the same name and were renamed, for example to "Same (3)".');
    const renamedBefore = await ensureArchive(root);
    assert.deepEqual([renamedBefore.galleries, renamedBefore.warning], [renamed.galleries, null], 'The new names stay, and the user reads about them once.');

    await fs.writeFile(archiveFile, '[]');
    const empty = await ensureArchive(root);
    assert.deepEqual([empty.galleries, empty.warning], [[{ name: 'Default', characters: [] }], null], 'The first character needs a collection.');

    const noText = { toString: 'no function' };
    const harmless = { id: 'harmless', name: 'Harmless', title: 1066, note: null, created: 'once', modified: true, coverIndex: '1', images: ['a.png', 'b.png'] };
    const oddText = JSON.stringify([{ name: 'Court', characters: [
      { id: 'objects', name: 'Objects', dna: 'kept', title: noText, note: noText, created: noText, modified: [], coverIndex: noText, tags: 'king', images: 'portrait.png' },
      { id: 'tags', name: 'Tags', tags: ['king', 1066, null, noText] },
      { id: 'portraits', name: 'Portraits', images: [null, 'a.png', 5, '', 'b.png', noText], coverIndex: 4 },
      harmless,
    ] }]);
    await fs.writeFile(archiveFile, oddText);
    const odd = await ensureArchive(root, { now: () => 123463 });
    assert.deepEqual(odd.galleries, [{ name: 'Court', characters: [{ id: 'objects', name: 'Objects', dna: 'kept' }, { id: 'tags', name: 'Tags', tags: ['king', '1066'] }, { id: 'portraits', name: 'Portraits', images: ['a.png', 'b.png'], coverIndex: 1 }, harmless] }], 'A value the gallery cannot show must not cost the record, and one it can show stays. The cover is still the same portrait.');
    assert.equal(odd.warning, '3 characters were loaded without their damaged values. A recovery copy of the original archive was saved as galleries.json.corrupt-123463.', 'Every character was loaded, so no entry is lost.');
    assert.equal(await fs.readFile(odd.recoveryFile, 'utf8'), oddText);

    await saveArchive(root, [{ name: 'Saved', characters: [] }]);
    assert.deepEqual(JSON.parse(await fs.readFile(path.join(root, 'galleries.json'), 'utf8')), [{ name: 'Saved', characters: [] }]);

    const longName = [{ name: 'L'.repeat(121), characters: [] }, { name: 'Court', characters: [] }];
    await fs.writeFile(path.join(root, 'galleries.json'), JSON.stringify(longName));
    const capped = await ensureArchive(root);
    assert.equal(capped.galleries[0].name, 'L'.repeat(120), 'Collections beyond the shared name limit are shortened on load.');
    assert.equal(capped.galleries[1].name, 'Court');
    assert.match(capped.warning, /120 characters/);
    assert.equal(capped.recoveryFile, null, 'A valid archive is not quarantined over a long name.');

    const sharedPrefix = 'N'.repeat(120);
    const collidingNames = [
      { name: `${sharedPrefix}a`, characters: [{ id: 'a', name: 'Record A' }] },
      { name: `${sharedPrefix}b`, characters: [{ id: 'b', name: 'Record B' }] },
    ];
    await fs.writeFile(path.join(root, 'galleries.json'), JSON.stringify(collidingNames));
    const unique = await ensureArchive(root);
    assert.equal(new Set(unique.galleries.map((gallery) => gallery.name.toLowerCase())).size, 2, 'Name capping cannot merge two collection identities.');
    assert.ok(unique.galleries.every((gallery) => gallery.name.length <= 120));
    assert.equal(unique.galleries[0].characters[0].id, 'a');
    assert.equal(unique.galleries[1].characters[0].id, 'b');

    /* Data removed from the archive must not live on in a recovery copy. */
    const retentionRoot = await fs.mkdtemp(path.join(os.tmpdir(), 'ck3-archive-retention-'));
    try {
      const privateRecord = { id: 'private', name: 'Private record', note: 'private note', dna: 'genes={ hair_color={ 1 2 3 4 } }', images: [] };
      const damagedArchive = JSON.stringify([{ name: 'Private Court', characters: [privateRecord, { id: 'broken', name: 'Broken', dna: 5 }] }]);
      const retentionFile = path.join(retentionRoot, 'galleries.json');
      await fs.writeFile(retentionFile, damagedArchive);
      const recoveredPrivate = await ensureArchive(retentionRoot, { now: () => 123464 });
      const privateBackup = path.join(retentionRoot, 'galleries.json.corrupt-123464');
      assert.equal(recoveredPrivate.recoveryFile, privateBackup);
      assert.equal(await fs.readFile(privateBackup, 'utf8'), damagedArchive);

      const edited = [{ name: 'Private Court', characters: [{ ...privateRecord, note: 'edited note' }] }];
      assert.deepEqual(await saveArchive(retentionRoot, edited), { recoveryCopiesRemoved: 0 }, 'An edit that removes no archive content leaves recovery copies alone.');
      assert.equal(await fs.readFile(privateBackup, 'utf8'), damagedArchive);

      assert.deepEqual(await saveArchive(retentionRoot, [{ name: 'Private Court', characters: [] }]), { recoveryCopiesRemoved: 1 }, 'Removing a record removes its recovery copy.');
      await assert.rejects(fs.access(privateBackup), (error) => error.code === 'ENOENT', 'A deleted character must not survive in a recovery copy.');
      assert.equal((await fs.readdir(retentionRoot)).some((name) => name.startsWith('galleries.json.corrupt-')), false);
      assert.equal((await fs.readFile(retentionFile, 'utf8')).includes('private note'), false);

      await fs.writeFile(retentionFile, damagedArchive);
      const recoveredAgain = await ensureArchive(retentionRoot, { now: () => 123465 });
      const secondBackup = path.join(retentionRoot, 'galleries.json.corrupt-123465');
      assert.equal(recoveredAgain.recoveryFile, secondBackup);
      assert.deepEqual(await saveArchive(retentionRoot, [{ name: 'Renamed Court', characters: [privateRecord] }]), { recoveryCopiesRemoved: 1 }, 'Removing a collection name also removes its recovery copy.');
      await assert.rejects(fs.access(secondBackup), (error) => error.code === 'ENOENT', 'A deleted collection name must not survive in a recovery copy.');

      await fs.writeFile(retentionFile, damagedArchive);
      await ensureArchive(retentionRoot, { now: () => 123466 });
      const thirdBackup = path.join(retentionRoot, 'galleries.json.corrupt-123466');
      await fs.writeFile(retentionFile, '{ broken');
      assert.deepEqual(await saveArchive(retentionRoot, [{ name: 'Private Court', characters: [privateRecord] }]), { recoveryCopiesRemoved: 1 }, 'A save that cannot read the previous archive still removes recovery copies it cannot compare.');
      await assert.rejects(fs.access(thirdBackup), (error) => error.code === 'ENOENT');
    } finally {
      await fs.rm(retentionRoot, { recursive: true, force: true });
    }

    console.log('Archive store test passed: fresh setup, corrupt-file recovery, invalid-root recovery, damaged-entry recovery, odd values, warnings, unique IDs and names, name capping, recovery cleanup after deletion, and atomic saves.');
  } finally {
    await fs.rm(root, { recursive: true, force: true });
  }
}

main().catch((error) => { console.error(error); process.exitCode = 1; });
