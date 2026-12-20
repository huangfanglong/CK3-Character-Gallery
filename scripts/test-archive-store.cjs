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
    console.log('Archive store test passed: fresh setup, corrupt-file recovery, invalid-root recovery, warnings, unique name capping, and atomic saves.');
  } finally {
    await fs.rm(root, { recursive: true, force: true });
  }
}

main().catch((error) => { console.error(error); process.exitCode = 1; });
