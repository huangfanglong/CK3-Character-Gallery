const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const crypto = require('node:crypto');

const context = {
  console,
  crypto,
  state: {
    galleries: [{ name: 'Court', characters: [] }, { name: 'Other', characters: [] }],
    activeGallery: 'Court', activeId: null, focusContext: 'character', selectedVariantIndex: null,
    preview: false, modal: null, sort: 'recent', allGalleries: false, libraryReady: true,
  },
  saveResult: true,
  renderCalls: 0,
  render() { context.renderCalls += 1; },
  showToast() {},
  cancelBatchSelection() {},
  resetSelection(id = null) { context.state.activeId = id; context.state.focusContext = 'character'; context.state.selectedVariantIndex = null; },
  cleanupUnusedPortraits: async () => 0,
};
context.getGallery = () => context.state.galleries.find((gallery) => gallery.name === context.state.activeGallery) || context.state.galleries[0];
context.saveLibrary = async () => context.saveResult;
vm.createContext(context);
const stateSource = fs.readFileSync(require.resolve('../renderer/state.js'), 'utf8');
vm.runInContext(stateSource.slice(
  stateSource.indexOf('function localPreviewGalleries()'),
  stateSource.indexOf('function hasMaximumPortraits'),
), context);
vm.runInContext(fs.readFileSync(require.resolve('../renderer/character-records.js'), 'utf8'), context);

(async () => {
  const created = await context.createCharacterRecord({ name: '  Ragnhild  ', dna: 'dna-value', galleryName: 'Court' });
  assert.equal(created.character.name, 'Ragnhild');
  assert.equal(created.character.dna, 'dna-value');
  assert.equal(context.state.activeId, created.character.id);
  assert.equal(context.state.galleries[0].characters.length, 1);
  const rendersAfterSelection = context.renderCalls;

  const automatic = await context.createCharacterRecord({ name: '', galleryName: 'Other', select: false });
  const second = await context.createCharacterRecord({ name: '', galleryName: 'Other', select: false });
  assert.equal(automatic.character.name, 'Unnamed character');
  assert.equal(second.character.name, 'Unnamed character 2');
  assert.equal(context.renderCalls, rendersAfterSelection, 'Background dock creation leaves rendering to saveLibrary instead of rendering twice.');
  assert.equal(context.state.activeId, created.character.id, 'Background quick-add must not change the current selection.');

  await assert.rejects(() => context.createCharacterRecord({ name: 'Nobody', galleryName: 'Deleted collection' }), /no longer exists/);
  assert.equal(context.state.galleries[0].characters.length, 1);

  context.saveResult = false;
  await assert.rejects(() => context.createCharacterRecord({ name: 'Unsaved', galleryName: 'Court' }), /could not be saved/);
  assert.equal(context.state.galleries[0].characters.length, 1, 'A failed initial save rolls back only the new record.');
  assert.equal(context.state.activeId, created.character.id);
  context.saveResult = true;

  const current = context.state.galleries[0].characters[0];
  await assert.rejects(() => context.removeCreatedCharacter({ characterId: current.id, galleryName: 'Court', expectedModified: current.modified - 1 }), /changed since/);
  assert.equal(context.state.galleries[0].characters.length, 1, 'Undo refuses to remove a record changed elsewhere.');
  const removed = await context.removeCreatedCharacter({ characterId: current.id, galleryName: 'Court', expectedModified: current.modified });
  assert.equal(removed.character.id, current.id);
  assert.equal(context.state.galleries[0].characters.length, 0);

  context.saveResult = true;
  const restored = await context.createCharacterRecord({ name: 'Restore failure', galleryName: 'Court' });
  context.saveResult = false;
  await assert.rejects(() => context.removeCreatedCharacter({ characterId: restored.character.id, galleryName: 'Court', expectedModified: restored.character.modified }), /could not be saved/);
  assert.equal(context.state.galleries[0].characters[0].id, restored.character.id, 'A failed undo restores the record.');
  context.saveResult = true;
  context.state.preview = true;
  context.state.previewArchive = [{ name: 'Default', characters: [] }, { name: 'Empty Sidecasts', characters: [] }];
  context.state.galleries = [{ name: 'Preview', characters: [{ id: 'demo', name: 'Demo' }] }];
  context.state.activeGallery = 'Preview';
  const firstPreview = await context.createCharacterRecord({ name: 'First real character', select: true });
  assert.equal(context.state.preview, false);
  assert.deepEqual(context.state.galleries.map((gallery) => gallery.name), ['Default', 'Empty Sidecasts'], 'First creation preserves every real empty collection.');
  assert.equal(context.state.galleries.flatMap((gallery) => gallery.characters).some((character) => character.id === 'demo'), false, 'Demo records never enter the real archive.');
  assert.equal(firstPreview.galleryName, 'Default');
  assert.equal(context.state.activeGallery, 'Default');

  context.state.preview = true;
  context.state.previewArchive = [{ name: 'Default', characters: [] }, { name: 'Still Empty', characters: [] }];
  context.state.galleries = [{ name: 'Preview', characters: [{ id: 'demo', name: 'Demo' }] }];
  context.state.activeGallery = 'Preview';
  const previewGalleries = context.state.galleries;
  const previewArchive = context.state.previewArchive;
  context.saveResult = false;
  await assert.rejects(() => context.createCharacterRecord({ name: 'Unsaved preview', select: false }), /could not be saved/);
  assert.equal(context.state.preview, true);
  assert.equal(context.state.galleries, previewGalleries, 'A failed first quick-add restores the preview library.');
  assert.equal(context.state.previewArchive, previewArchive);
  assert.equal(previewArchive[0].characters.length, 0, 'A failed first save does not leave a record in the real collection.');
  context.state.preview = false;
  context.state.previewArchive = null;
  context.state.galleries = [{ name: 'Court', characters: [] }];
  context.saveResult = true;

  const raceSource = { name: 'Race Source', characters: [{ id: 'race-source', name: 'Race Source', images: [], dna: '', tags: [], created: 1, modified: 1 }] };
  const raceTarget = { name: 'Race Target', characters: [] };
  context.state.galleries = [raceSource, raceTarget];
  context.state.activeGallery = raceSource.name;
  context.state.activeId = 'race-source';
  context.state.preview = false;
  context.resolveDuplicate = null;
  context.desktop = {
    duplicateCharacter: () => new Promise((resolve) => { context.resolveDuplicate = resolve; }),
    save: async () => context.saveResult,
    deleteImage: async () => true,
  };
  context.syncGameDockLibrary = () => {};
  context.readableError = (error, fallback) => error?.message || fallback;
  context.getActiveCharacter = () => context.getGallery()?.characters.find((character) => character.id === context.state.activeId) || null;
  vm.runInContext(fs.readFileSync(require.resolve('../renderer/persistence.js'), 'utf8'), context);
  const switching = context.duplicateSelectedCharacter();
  assert.equal(typeof context.resolveDuplicate, 'function');
  context.state.activeGallery = raceTarget.name;
  context.resetSelection();
  context.resolveDuplicate({ id: 'race-switch-copy', name: 'Race Source (Copy)', images: [], dna: '', tags: [], created: 2, modified: 2 });
  await switching;
  assert.equal(raceSource.characters.some((character) => character.id === 'race-switch-copy'), true, 'A delayed duplicate is filed in its original collection.');
  assert.equal(raceTarget.characters.length, 0);
  assert.equal(context.state.activeGallery, raceTarget.name);
  assert.equal(context.state.activeId, null, 'Duplication completion does not steal a newer collection selection.');

  raceSource.characters = raceSource.characters.filter((character) => character.id === 'race-source');
  context.state.activeGallery = raceSource.name;
  context.resetSelection('race-source');
  const deleting = context.duplicateSelectedCharacter();
  assert.equal(typeof context.resolveDuplicate, 'function');
  context.state.galleries = [raceTarget];
  context.state.activeGallery = raceTarget.name;
  context.resetSelection();
  context.resolveDuplicate({ id: 'race-delete-copy', name: 'Race Source (Copy)', images: [], dna: '', tags: [], created: 3, modified: 3 });
  await deleting;
  assert.equal(raceTarget.characters.length, 0, 'A duplicate whose source was deleted is not filed into the current collection.');

  /* After a failed start, the list says nothing about the archive on disk. */
  const messages = [];
  const unloaded = vm.createContext({
    state: { preview: false, libraryReady: false, galleries: [] },
    desktop: { saves: 0, async save() { this.saves += 1; return true; } },
    render() {}, syncGameDockLibrary() {}, showToast: (message) => messages.push(message), readableError: (error) => error.message,
  });
  vm.runInContext(fs.readFileSync(require.resolve('../renderer/persistence.js'), 'utf8'), unloaded);
  for (const preview of [false, true]) {
    messages.length = 0;
    unloaded.state.preview = preview;
    assert.equal(await unloaded.saveLibrary(), false, 'A refused save is never reported as saved.');
    assert.equal(unloaded.desktop.saves, 0, 'A gallery that never loaded must not replace the archive on disk.');
    assert.match(messages.at(-1), /^Nothing was saved/);
  }
  unloaded.state.libraryReady = true;
  assert.equal(await unloaded.saveLibrary(), true, 'The sample gallery of a first start has nothing to save.');
  assert.equal(unloaded.desktop.saves, 0);
  unloaded.state.preview = false;
  assert.equal(await unloaded.saveLibrary(), true);
  assert.equal(unloaded.desktop.saves, 1);
  console.log('Character record tests passed: shared creation, preview safety, rollback, guarded undo, deferred duplication isolation, and no save after a failed start.');
})().catch((error) => { console.error(error); process.exitCode = 1; });
