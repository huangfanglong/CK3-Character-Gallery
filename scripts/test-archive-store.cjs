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
    assert.match(salvaged.warning, /^5 damaged entries could not be loaded\..*galleries\.json\.corrupt-123459\.$/);
    assert.equal(salvaged.recoveryFile, `${archiveFile}.corrupt-123459`);
    assert.equal(await fs.readFile(salvaged.recoveryFile, 'utf8'), damagedText, 'The recovery copy is the untouched original.');
    assert.deepEqual(JSON.parse(await fs.readFile(archiveFile, 'utf8')), usable);
    const reopened = await ensureArchive(root, { now: () => 123460 });
    assert.deepEqual([reopened.galleries, reopened.warning, reopened.recoveryFile], [usable, null, null], 'The cleaned archive opens without another warning.');

    await fs.writeFile(archiveFile, damagedText);
    await fs.mkdir(`${archiveFile}.corrupt-123461`);
    await assert.rejects(ensureArchive(root, { now: () => 123461 }));
    assert.equal(await fs.readFile(archiveFile, 'utf8'), damagedText, 'Damaged entries are never dropped without a recovery copy.');

    await fs.writeFile(archiveFile, JSON.stringify([{ name: 'L'.repeat(121), characters: [intact, { id: 'nameless' }] }]));
    const both = await ensureArchive(root, { now: () => 123462 });
    assert.match(both.warning, /^1 damaged entry could not be loaded\. .* Collection names longer than 120 characters were shortened on load\.$/);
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
    console.log('Archive store test passed: fresh setup, corrupt-file recovery, invalid-root recovery, damaged-entry recovery, warnings, unique IDs, unique name capping, and atomic saves.');
  } finally {
    await fs.rm(root, { recursive: true, force: true });
  }
}

main().catch((error) => { console.error(error); process.exitCode = 1; });
