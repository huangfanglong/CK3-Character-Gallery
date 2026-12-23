async function duplicateSelectedCharacter() {
  const gallery = getGallery();
  const character = getActiveCharacter();
  if (!gallery || !character) return showToast('Select a character before duplicating it.', 'info');
  if (!desktop?.duplicateCharacter) return showToast('Character duplication is unavailable.', 'info');
  try {
    const duplicate = await desktop.duplicateCharacter(character, `${character.name} (Copy)`);
    if (!state.galleries.includes(gallery)) {
      await cleanupUnusedPortraits(duplicate.images || []);
      throw new Error('The source collection no longer exists. The duplicated portrait files were removed.');
    }
    gallery.characters.push(duplicate);
    const selectDuplicate = !state.allGalleries && state.activeGallery === gallery.name && state.activeId === character.id;
    if (selectDuplicate) resetSelection(duplicate.id);
    state.modal = null;
    render();
    if (await saveLibrary()) showToast(`Character record duplicated in ${gallery.name}.`, 'success');
    else {
      gallery.characters = gallery.characters.filter((item) => item.id !== duplicate.id);
      if (selectDuplicate) resetSelection(character.id);
      state.imageUrls.delete(duplicate.id);
      render();
      await cleanupUnusedPortraits(duplicate.images);
    }
  } catch (error) { showToast(readableError(error, 'The character could not be duplicated.'), 'info'); }
}

async function transferCharacters(mode, destinationName, characterIds) {
  const source = getGallery();
  const destination = state.galleries.find((gallery) => gallery.name === destinationName);
  const selectedIds = new Set(characterIds);
  const characters = source?.characters.filter((character) => selectedIds.has(character.id)) || [];
  if (!characters.length || !destination || destination === source || state.preview) return;
  const sourceCharacters = [...source.characters];
  const destinationCharacters = [...destination.characters];
  const selection = {
    activeId: state.activeId,
    focusContext: state.focusContext,
    selectedVariantIndex: state.selectedVariantIndex,
    batchMode: state.batchMode,
    selectedCharacterIds: [...state.selectedCharacterIds],
  };
  const transferred = mode === 'copy'
    ? characters.map((character) => ({ ...character, id: crypto.randomUUID(), images: [...(character.images || [])], tags: [...(character.tags || [])], created: Date.now(), modified: Date.now() }))
    : characters;
  destination.characters.push(...transferred);
  if (mode === 'move') {
    source.characters = source.characters.filter((character) => !selectedIds.has(character.id));
    resetSelection();
    cancelBatchSelection(false);
  }
  state.modal = null;
  state.transferCharacterIds = [];
  render();
  if (await saveLibrary()) {
    const label = characters.length === 1 ? 'Record' : `${characters.length} records`;
    showToast(mode === 'copy' ? `${label} copied to ${destination.name}.` : `${label} moved to ${destination.name}.`, 'success');
    return;
  }
  source.characters = sourceCharacters;
  destination.characters = destinationCharacters;
  state.activeId = selection.activeId;
  state.focusContext = selection.focusContext;
  state.selectedVariantIndex = selection.selectedVariantIndex;
  state.batchMode = selection.batchMode;
  state.selectedCharacterIds = new Set(selection.selectedCharacterIds);
  render();
}

function uniqueCollectionName(baseName) {
  const base = baseName.slice(0, MAX_COLLECTION_NAME_LENGTH);
  let name = base;
  let suffix = 2;
  while (state.galleries.some((gallery) => gallery.name.toLowerCase() === name.toLowerCase())) {
    const suffixText = ` (${suffix++})`;
    name = `${base.slice(0, MAX_COLLECTION_NAME_LENGTH - suffixText.length)}${suffixText}`;
  }
  return name;
}

async function duplicateActiveGallery() {
  const gallery = getGallery();
  if (!gallery || state.preview || !desktop) return;
  const duplicateName = uniqueCollectionName(`${gallery.name} Copy`);
  try {
    const duplicate = await desktop.duplicateGallery(gallery, duplicateName);
    /* Another collection can have taken the name while the portraits were copied. */
    duplicate.name = uniqueCollectionName(duplicate.name);
    const sourceIndex = state.galleries.indexOf(gallery);
    state.galleries.splice(sourceIndex + 1, 0, duplicate);
    state.activeGallery = duplicate.name;
    resetSelection();
    clearFilters(false);
    state.filterPanelOpen = false;
    state.sort = gallerySortMode(duplicate);
    cancelBatchSelection(false);
    render();
    if (await saveLibrary()) showToast(`Collection "${duplicate.name}" created.`, 'success');
    else {
      state.galleries = state.galleries.filter((item) => item !== duplicate);
      state.activeGallery = gallery.name;
      resetSelection();
      render();
      await cleanupUnusedPortraits(duplicate.characters.flatMap((character) => character.images || []));
    }
  } catch (error) { showToast(readableError(error, 'The collection could not be duplicated.'), 'info'); }
}

async function copyDna() {
  const character = getActiveCharacter(); if (!character?.dna) return showToast('This character has no DNA yet.', 'info');
  try { await navigator.clipboard.writeText(character.dna); playQuickLookWave(); showToast('DNA copied to clipboard.', 'success'); }
  catch { showToast('DNA could not be copied to the clipboard.', 'info'); }
}

/* Without its archive, the gallery is empty or a sample, while the file on disk is not. */
function archiveIsOpen(action) {
  if (state.libraryReady) return true;
  showToast(`Nothing was ${action}, because your archive is not open. Choose Try again in the gallery first.`, 'info');
  return false;
}

async function saveLibrary() {
  if (!desktop) return true;
  if (!archiveIsOpen('saved')) return false;
  if (state.preview) return true;
  const galleries = state.galleries.map((gallery) => ({
    ...gallery,
    characters: gallery.characters.map((character) => Object.fromEntries(
      Object.entries(character).filter(([key]) => !key.startsWith('_')),
    )),
  }));
  try {
    const saved = await desktop.save(galleries);
    if (!saved) throw new Error('The archive save did not complete.');
    if (saved.recoveryCopiesRemoved && state.startupWarning.includes('recovery copy')) state.startupWarning = '';
    syncGameDockLibrary();
    render();
    return true;
  } catch (error) {
    render();
    const detail = readableError(error, 'Unknown storage error.');
    showToast(`The archive could not be saved. Your latest changes may not persist. ${detail}`, 'info');
    return false;
  }
}

function referencedImagePaths() {
  return new Set(state.galleries.flatMap((gallery) => gallery.characters.flatMap((character) => character.images || [])));
}

async function cleanupUnusedPortraits(imagePaths) {
  if (!desktop) return 0;
  const referenced = referencedImagePaths();
  const removable = [...new Set(imagePaths.filter((imagePath) => typeof imagePath === 'string' && imagePath && !referenced.has(imagePath)))];
  const results = await Promise.allSettled(removable.map((imagePath) => desktop.deleteImage(imagePath)));
  return results.filter((result) => result.status === 'rejected').length;
}

async function exportCollection() {
  if (!desktop) return showToast('Export is only available in the desktop app.', 'info');
  if (state.preview) return showToast('Start a local collection before exporting it.', 'info');
  try {
    const result = await desktop.exportGallery(getGallery());
    if (result?.folder) showToast(`Collection exported to ${result.folder}`, 'success');
  } catch (error) { showToast(readableError(error, 'The collection could not be exported.'), 'info'); }
}

async function importCollection() {
  if (!desktop) return showToast('Import is only available in the desktop app.', 'info');
  if (!archiveIsOpen('imported')) return;
  let selection;
  try { selection = await desktop.chooseGallery(); }
  catch (error) { showToast(readableError(error, 'The selected folder could not be read.'), 'info'); return; }
  if (!selection) return;
  const folder = typeof selection === 'string' ? selection : selection.folder;
  let suggestedName = typeof selection === 'string' ? '' : selection.suggestedName;
  if (suggestedName) suggestedName = uniqueCollectionName(suggestedName);
  showImportModal(folder, suggestedName);
}
