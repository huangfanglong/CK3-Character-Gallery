/* The renderer is deliberately dependency-light: the archive is fast, local, and keyboard-friendly. */
const desktop = window.galleryDesktop;

const app = document.querySelector('#app');
const SORT_OPTIONS = [['recent', 'Recently modified'], ['custom', 'Custom'], ['name', 'Name A-Z'], ['oldest', 'Oldest first']];
const IMAGE_FILE_PATTERN = /\.(png|jpe?g|bmp|gif|webp)$/i;

function isSortMode(value) {
  return SORT_OPTIONS.some(([sortMode]) => sortMode === value);
}

function isSupportedImageFile(value) {
  return IMAGE_FILE_PATTERN.test(value);
}

function escapeHtml(value = '') {
  return String(value).replace(/[&<>'"]/g, (character) => ({
    '&': '&amp;', '<': '&lt;', '>': '&gt;', "'": '&#039;', '"': '&quot;'
  }[character]));
}

function noteTags(note = '') {
  const tags = [];
  const seen = new Set();
  for (const match of String(note).matchAll(/(^|[\s,])#([^,\s#]+)/g)) {
    const tag = match[2].toLowerCase();
    if (!seen.has(tag)) { seen.add(tag); tags.push(tag); }
  }
  return tags;
}

function highlightedNoteMarkup(note = '') {
  const value = String(note);
  let markup = '';
  let cursor = 0;
  for (const match of value.matchAll(/(^|[\s,])#([^,\s#]+)/g)) {
    const tagStart = match.index + match[1].length;
    const tagEnd = match.index + match[0].length;
    markup += escapeHtml(value.slice(cursor, tagStart));
    markup += `<mark class="note-tag-token">${escapeHtml(value.slice(tagStart, tagEnd))}</mark>`;
    cursor = tagEnd;
  }
  markup += escapeHtml(value.slice(cursor));
  return markup || ' ';
}

function characterTags(character) {
  const tagsFromNote = noteTags(character.note);
  return tagsFromNote.length ? tagsFromNote : Array.isArray(character.tags) ? character.tags : [];
}

function activeFilterCount() {
  return (state.filters.dna === 'all' ? 0 : 1)
    + (state.filters.favorites ? 1 : 0)
    + state.filters.tags.size;
}

function availableTags() {
  return [...new Set(getViewCharacters()
    .flatMap(characterTags)
    .map((tag) => String(tag).trim().toLowerCase())
    .filter(Boolean))]
    .sort((a, b) => a.localeCompare(b));
}

function clearFilters(renderPage = true) {
  state.filters = { dna: 'all', favorites: false, tags: new Set() };
  if (renderPage) render();
}

function getGallery() {
  return state.galleries.find((gallery) => gallery.name === state.activeGallery) || state.galleries[0];
}

/* Writes always use the owning collection. The flattened source is read-only and is never
   passed to gallery mutations, which keeps All characters safe across collection boundaries. */
function getCharacters() {
  return getGallery()?.characters || [];
}

function getViewCharacters() {
  return state.allGalleries ? state.galleries.flatMap((gallery) => gallery.characters) : getCharacters();
}

function galleryForCharacter(characterId) {
  return state.galleries.find((gallery) => gallery.characters.some((character) => character.id === characterId)) || null;
}

function bindCharacterGallery(characterId) {
  const gallery = galleryForCharacter(characterId);
  if (gallery) state.activeGallery = gallery.name;
  return gallery;
}

function getActiveCharacter() {
  return getCharacters().find((character) => character.id === state.activeId) || null;
}

function gallerySortMode(gallery = getGallery()) {
  return isSortMode(gallery?.sortMode)
    ? gallery.sortMode
    : 'recent';
}

function normalizedCharacter(character) {
  const normalized = {
    ...character,
    tags: characterTags(character),
    images: Array.isArray(character.images) ? character.images : [],
    status: character.dna?.trim() ? 'ready' : 'draft',
    title: character.title === 'Uncatalogued character' ? '' : character.title || '',
    variants: character.variants || character.images?.length || 0,
  };
  const nameColor = normalizeAppearanceColor(character.nameColor);
  const titleColor = normalizeAppearanceColor(character.titleColor);
  const titleGlowColor = normalizeAppearanceColor(character.titleGlowColor);
  if (nameColor) normalized.nameColor = nameColor; else delete normalized.nameColor;
  if (titleColor) normalized.titleColor = titleColor; else delete normalized.titleColor;
  if (titleGlowColor) normalized.titleGlowColor = titleGlowColor; else delete normalized.titleGlowColor;
  return normalized;
}

function visibleCharacters() {
  let characters = getViewCharacters().map(normalizedCharacter);
  const query = state.query.trim().toLowerCase();
  if (query) {
    if (query.startsWith('tag:') || query.startsWith('tags:')) {
      const tags = query.replace(/^tags?:/, '').split(',').map((tag) => tag.trim()).filter(Boolean);
      characters = characters.filter((character) => tags.every((tag) => character.tags.map((item) => item.toLowerCase()).includes(tag)));
    } else {
      characters = characters.filter((character) => `${character.name} ${character.title} ${character.tags.join(' ')}`.toLowerCase().includes(query));
    }
  }
  if (state.filters.dna === 'drafts') characters = characters.filter((character) => character.status === 'draft');
  if (state.filters.favorites) characters = characters.filter((character) => state.favorites.has(character.id));
  if (state.filters.tags.size) {
    characters = characters.filter((character) => {
      const tags = new Set(character.tags.map((tag) => tag.toLowerCase()));
      return [...state.filters.tags].every((tag) => tags.has(tag));
    });
  }
  if (state.sort !== 'custom') {
    characters.sort((a, b) => {
      if (state.sort === 'name') return a.name.localeCompare(b.name);
      if (state.sort === 'oldest') return (a.created || 0) - (b.created || 0);
      return (b.modified || b.created || 0) - (a.modified || a.created || 0);
    });
  }
  return characters;
}

function imageUrlFor(character, variantIndex = 0) {
  const link = character._imageUrl || character.imageUrl;
  return state.imageUrls.get(character.id)?.[variantIndex]
    || (variantIndex === 0 && typeof link === 'string' ? link : null);
}

function coverVariantIndex(character) {
  const count = character.images?.length || (state.preview ? character.variants || 0 : 0);
  if (!count) return 0;
  const index = Number(character.coverIndex) || 0;
  return Math.max(0, Math.min(index, count - 1));
}

function portraitMarkup(character, size = 'card', variantIndex = 0) {
  const image = imageUrlFor(character, variantIndex);
  if (image?.split(/[?#]/, 1)[0].toLowerCase().endsWith('.webm')) {
    const playback = ['list-preview', 'thumb'].includes(size) || (size === 'card' && state.livingContact) ? 'interaction' : 'viewport';
    return `<video class="portrait-image portrait-video ${size}" src="${escapeHtml(image)}" data-portrait-playback="${playback}" loop muted playsinline preload="metadata" aria-label="${escapeHtml(character.name)} portrait"></video>`;
  }
  if (image) return `<img class="portrait-image ${size}" src="${escapeHtml(image)}" alt="${escapeHtml(character.name)} portrait" />`;
  return `<div class="portrait-placeholder ${size}" aria-label="No portrait available"><span class="silhouette-head"></span><span class="silhouette-shoulders"></span></div>`;
}

function icon(name) {
  const paths = {
    search: '<circle cx="11" cy="11" r="7"></circle><path d="m20 20-4-4"></path>',
    plus: '<path d="M12 5v14M5 12h14"></path>',
    close: '<path d="m6 6 12 12M18 6 6 18"></path>',
    sliders: '<path d="M4 6h16M7 12h10M10 18h4"></path>',
    grid: '<rect x="4" y="4" width="6" height="6" rx="1"></rect><rect x="14" y="4" width="6" height="6" rx="1"></rect><rect x="4" y="14" width="6" height="6" rx="1"></rect><rect x="14" y="14" width="6" height="6" rx="1"></rect>',
    columns: '<rect x="3" y="5" width="5" height="14" rx="1"></rect><rect x="10" y="5" width="5" height="14" rx="1"></rect><rect x="17" y="5" width="4" height="14" rx="1"></rect>',
    list: '<path d="M8 6h12M8 12h12M8 18h12"></path><path d="M4 6h.01M4 12h.01M4 18h.01"></path>',
    motion: '<path d="m9 7 8 5-8 5z"></path><path d="M4 8v8M2 10v4"></path>',
    copy: '<rect x="8" y="8" width="10" height="10" rx="2"></rect><path d="M6 16H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"></path>',
    star: '<path d="m12 3 2.8 5.7 6.2.9-4.5 4.4 1.1 6.2-5.6-2.9-5.6 2.9 1.1-6.2L3 9.6l6.2-.9z"></path>',
    more: '<circle cx="5" cy="12" r="1"></circle><circle cx="12" cy="12" r="1"></circle><circle cx="19" cy="12" r="1"></circle>',
    arrow: '<path d="M5 12h14M13 6l6 6-6 6"></path>',
    download: '<path d="M12 4v11M8 11l4 4 4-4M5 20h14"></path>',
    check: '<path d="m5 12 4 4L19 6"></path>',
    edit: '<path d="M12 20h9"></path><path d="M16.5 3.5a2.1 2.1 0 0 1 3 3L8 18l-4 1 1-4z"></path>',
    palette: '<path d="M12 3a9 9 0 0 0 0 18h1.5a2 2 0 0 0 0-4H12a2 2 0 0 1 0-4h3a6 6 0 0 0 0-12z"></path><circle cx="7.5" cy="10.5" r=".8"></circle><circle cx="9" cy="6.8" r=".8"></circle><circle cx="13" cy="6" r=".8"></circle>',
    trash: '<path d="M4 7h16M9 7V4h6v3M7 7l1 13h8l1-13M10 11v5M14 11v5"></path>',
    warning: '<path d="M12 4 21 20H3z"></path><path d="M12 9v5M12 17h.01"></path>',
    chevron: '<path d="m7 10 5 5 5-5"></path>',
  };
  return `<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${paths[name] || paths.more}</svg>`;
}

let lastRenderedActiveId = null;
let quickLookReturnId = null;
let pendingLibraryTransition = null;
let portraitSourceRequest = null;
const MAX_ANIMATED_PORTRAIT_BYTES = 50 * 1024 * 1024;

async function runPortraitSourceRequest(operation) {
  if (portraitSourceRequest) return undefined;
  const request = { modal: state.modal, promise: Promise.resolve().then(operation) };
  portraitSourceRequest = request;
  try {
    const source = await request.promise;
    if (state.modal !== request.modal || state.cropSession || state.captureSession) {
      if (source?.sourceId) releaseCropSource(source);
      return undefined;
    }
    return source;
  } catch (error) {
    if (state.modal !== request.modal || state.cropSession || state.captureSession) return undefined;
    throw error;
  }
  finally { if (portraitSourceRequest === request) portraitSourceRequest = null; }
}

function activePortraitTarget() {
  const gallery = getGallery();
  const character = getActiveCharacter();
  return gallery && character ? { characterId: character.id, galleryName: gallery.name } : null;
}

function characterForPortraitTarget(target) {
  if (!target?.characterId || !target.galleryName) return null;
  return state.galleries.find((gallery) => gallery.name === target.galleryName)?.characters.find((character) => character.id === target.characterId) || null;
}

let portraitLoadMoreObserver = null;
const imageUrlSignatures = new WeakMap();
const imageUrlRequests = new Map();
let imageUrlRenderQueued = false;

function imagePathsFor(character) {
  return (character?.images || []).filter(Boolean);
}

function imagePathSignature(paths) {
  return JSON.stringify(paths);
}

function imageUrlRecords(records) {
  const required = records.slice(0, state.visibleLimit || 48);
  if (state.activeId && ['character', 'variant'].includes(state.focusContext)) {
    const active = getActiveCharacter();
    if (active) required.push(active);
  }
  comparisonRecords().forEach(({ character }) => required.push(character));
  return [...new Map(required.filter(Boolean).map((character) => [character.id, character])).values()];
}

function cachedImageUrls(character, paths, signature) {
  const existing = state.imageUrls.get(character.id);
  if (!existing || existing.length !== paths.length) return false;
  const previousSignature = imageUrlSignatures.get(existing);
  // URL arrays supplied by portrait mutations and integrations are already resolved.
  return previousSignature === undefined || previousSignature === signature;
}

function queueImageUrlRender() {
  if (imageUrlRenderQueued) return;
  imageUrlRenderQueued = true;
  queueMicrotask(() => {
    imageUrlRenderQueued = false;
    render();
  });
}

function ensureImageUrls(character) {
  const paths = imagePathsFor(character);
  const signature = imagePathSignature(paths);
  if (cachedImageUrls(character, paths, signature)) return Promise.resolve(false);
  if (!paths.length) {
    const hadUrls = Boolean(state.imageUrls.get(character.id)?.length);
    const urls = [];
    imageUrlSignatures.set(urls, signature);
    state.imageUrls.set(character.id, urls);
    return Promise.resolve(hadUrls);
  }
  const key = `${character.id}:${signature}`;
  const existingRequest = imageUrlRequests.get(key);
  if (existingRequest) return existingRequest;
  const request = Promise.all(paths.map((imagePath) => desktop.imageUrl(imagePath)))
    .then((urls) => {
      const current = galleryForCharacter(character.id)?.characters.find((item) => item.id === character.id);
      if (!current || imagePathSignature(imagePathsFor(current)) !== signature) return false;
      imageUrlSignatures.set(urls, signature);
      state.imageUrls.set(character.id, urls);
      return true;
    })
    .finally(() => {
      if (imageUrlRequests.get(key) === request) imageUrlRequests.delete(key);
    });
  imageUrlRequests.set(key, request);
  return request;
}

function syncPortraitLoadMore(total) {
  portraitLoadMoreObserver?.disconnect();
  portraitLoadMoreObserver = null;
  const placeholders = app.querySelectorAll('[data-load-more]');
  const scrollContainer = app.querySelector('.main-content');
  if (!placeholders.length || !scrollContainer) return;
  const observer = new IntersectionObserver((entries) => {
    if (portraitLoadMoreObserver !== observer) return;
    let lastRequestedRecord = state.visibleLimit;
    for (const { isIntersecting, target } of entries) {
      if (isIntersecting) lastRequestedRecord = Math.max(lastRequestedRecord, Number(target.dataset.loadMore));
    }
    if (lastRequestedRecord <= state.visibleLimit) return;
    const batches = Math.ceil((lastRequestedRecord - state.visibleLimit) / 48);
    state.visibleLimit = Math.min(total, state.visibleLimit + batches * 48);
    render();
  }, { root: scrollContainer, rootMargin: '0px 0px 640px 0px' });
  portraitLoadMoreObserver = observer;
  placeholders.forEach((placeholder) => observer.observe(placeholder));
}

function render(scope = 'all') {
  if (scope === 'selection') return renderSelection();
  if (scope === 'context') return renderContextMenu();
  if (scope === 'modal') return renderModal();
  if (scope === 'chrome') return renderChrome();
  const characters = visibleCharacters();
  morphAppContent(app, `${chromeMarkup()}<div class="app-shell">${sidebarMarkup(state.galleries)}${mainMarkup(characters)}${inspectorMarkup(getActiveCharacter(), characters)}</div>${state.modal || ''}${contextMenuMarkup()}`);
  syncCharacterAppearance(app);
  syncPortraitLoadMore(characters.length);
  syncPortraitPlayback(app, Boolean(state.modal), true);
  syncGalleryBatchSelection();
  resumeReorder();
  syncCollectionIndicator();
  const libraryTransition = pendingLibraryTransition;
  pendingLibraryTransition = null;
  animateLibraryTransition(libraryTransition);
  lastRenderedActiveId = state.activeId;
  if (state.focusDnaSave) focusWithoutScroll(app.querySelector('[data-action="save-dna"]'));
  if (state.sortMenuOpen) focusWithoutScroll(app.querySelector('[data-sort][aria-selected="true"]'));
  void updateImageUrls(characters).catch((error) => showToast(readableError(error, 'Portrait previews could not be loaded.'), 'info'));
  syncLiveGameSelection();
}

function focusWithoutScroll(element) {
  element?.focus({ preventScroll: true });
}

async function updateImageUrls(records = visibleCharacters()) {
  if (!desktop) return;
  const changed = await Promise.all(imageUrlRecords(records).map(ensureImageUrls));
  if (changed.some(Boolean)) queueImageUrlRender();
}

function renderSelection() {
  if (lastRenderedActiveId !== state.activeId) {
    if (lastRenderedActiveId) app.querySelector(`[data-character-id="${CSS.escape(lastRenderedActiveId)}"]`)?.classList.remove('selected');
    if (state.activeId && !state.batchMode) app.querySelector(`[data-character-id="${CSS.escape(state.activeId)}"]`)?.classList.add('selected');
    lastRenderedActiveId = state.activeId;
  }
  const current = app.querySelector('.quick-overlay') || app.querySelector('.app-shell > .inspector');
  const character = getActiveCharacter();
  const next = morphAppRegion(current, inspectorMarkup(character, character ? visibleCharacters() : []));
  if (next) syncCharacterAppearance(next);
  syncPortraitPlayback(app, Boolean(state.modal));
  syncLiveGameSelection();
}

function closeQuickLook() {
  const returnId = quickLookReturnId || state.activeId;
  quickLookReturnId = null;
  resetSelection();
  render('selection');
  const returnTarget = app.querySelector(`[data-character-id="${CSS.escape(returnId || '')}"]`);
  focusWithoutScroll(returnTarget || app.querySelector('#search-input'));
  if (returnTarget && !returnTarget.matches(':hover')) suppressPortraitFocusPlayback(returnTarget);
}

function navigateQuickLook(direction) {
  const records = visibleCharacters();
  const index = records.findIndex((character) => character.id === state.activeId);
  const nextIndex = index + direction;
  const next = records[nextIndex];
  if (!next) return;
  const origin = capturePortraitMotion(app.querySelector('.quick-sheet .inspector-portrait'));
  const needsGrowth = nextIndex >= state.visibleLimit;
  if (needsGrowth) state.visibleLimit = Math.min(records.length, Math.max(nextIndex + 1, state.visibleLimit + 48));
  quickLookReturnId ||= state.activeId;
  bindCharacterGallery(next.id);
  resetSelection(next.id);
  render(needsGrowth ? 'all' : 'selection');
  void animateQuickLookNavigation(origin, app.querySelector('.quick-sheet .inspector-portrait'), direction);
  focusWithoutScroll(app.querySelector(`[data-action="${direction < 0 ? 'previous' : 'next'}-character"]`));
}

function trapQuickLookFocus(event) {
  const sheet = app.querySelector('.quick-sheet');
  if (!sheet || state.modal || event.key !== 'Tab') return false;
  const controls = [...sheet.querySelectorAll('button:not(:disabled), input:not(:disabled), textarea:not(:disabled), [tabindex="0"]')];
  if (!controls.length) return false;
  const first = controls[0];
  const last = controls.at(-1);
  if (event.shiftKey && document.activeElement === first) {
    event.preventDefault();
    focusWithoutScroll(last);
    return true;
  }
  if (!event.shiftKey && document.activeElement === last) {
    event.preventDefault();
    focusWithoutScroll(first);
    return true;
  }
  if (!sheet.contains(document.activeElement)) {
    event.preventDefault();
    focusWithoutScroll(first);
    return true;
  }
  return false;
}

function renderChrome() {
  const current = app.querySelector('.window-chrome');
  const next = morphAppRegion(current, chromeMarkup());
  if (!current && next) app.prepend(next);
}

function renderContextMenu() {
  const current = app.querySelector('.context-menu');
  const next = morphAppRegion(current, contextMenuMarkup());
  if (!current && next) app.appendChild(next);
}

function renderModal() {
  renderChrome();
  if (!state.contextMenu) app.querySelector('.context-menu')?.remove();
  const current = app.querySelector('.modal-backdrop');
  const next = morphAppRegion(current, state.modal || '');
  if (!current && next) app.insertBefore(next, app.querySelector('.context-menu'));
  syncPortraitPlayback(app, Boolean(state.modal), !state.modal);
  if (state.focusDnaSave) focusWithoutScroll(app.querySelector('[data-action="save-dna"]'));
}

/* All UI events are delegated once from #app at boot; render() only morphs the DOM and never
   rebinds listeners. Branches that previously stopped propagation on their own elements still
   do so here, so the document-level modal/menu delegation keeps its original behavior. */
function installEventDelegation() {
  app.addEventListener('click', handleDelegatedClick);
  app.addEventListener('contextmenu', handleDelegatedContextMenu);
  app.addEventListener('keydown', handleDelegatedKeydown);
  app.addEventListener('input', handleDelegatedInput);
  app.addEventListener('change', handleDelegatedChange);
  app.addEventListener('focusin', (event) => {
    if (event.target.closest?.('.dna-modal') && event.target.dataset?.action !== 'save-dna') state.focusDnaSave = false;
    setPortraitPlaybackActive(event.target.closest?.('.variant-thumb'), true);
    setPortraitPlaybackActive(event.target.closest?.('.character-card'), true);
  });
  app.addEventListener('focusout', (event) => {
    const input = event.target;
    /* A render can remove the focused editor while morphChildren is still iterating.
       Finish after that stack so the rename's own render cannot re-enter DOM mutation. */
    if (input.id === 'gallery-name-input') queueMicrotask(() => { void finishInlineGalleryRename(input); });
    if (input.id === 'character-name-input') queueMicrotask(() => { void finishInlineCharacterNameRename(input); });
    const thumb = event.target.closest?.('.variant-thumb');
    if (thumb && !thumb.contains(event.relatedTarget) && !thumb.matches(':hover')) setPortraitPlaybackActive(thumb, false);
    const card = event.target.closest?.('.character-card');
    if (card && !card.contains(event.relatedTarget)) {
      allowPortraitFocusPlayback(card);
      if (!card.matches(':hover')) setPortraitPlaybackActive(card, false);
    }
  });
  app.addEventListener('mouseover', (event) => {
    const thumb = event.target.closest?.('.variant-thumb');
    if (thumb && !thumb.contains(event.relatedTarget)) setPortraitPlaybackActive(thumb, true);
  });
  app.addEventListener('mouseout', (event) => {
    const thumb = event.target.closest?.('.variant-thumb');
    if (thumb && !thumb.contains(event.relatedTarget) && !thumb.contains(document.activeElement)) setPortraitPlaybackActive(thumb, false);
  });
  /* scroll and mouseenter/mouseleave do not bubble, but capture-phase listeners still see them. */
  app.addEventListener('scroll', (event) => {
    if (event.target?.id === 'note-input') syncNoteHighlightScroll(event.target);
  }, true);
  app.addEventListener('mouseenter', (event) => {
    showTablePortraitPreview(event);
    if (event.target instanceof Element && event.target.matches('.character-card')) setPortraitPlaybackActive(event.target, true);
  }, true);
  app.addEventListener('mouseleave', (event) => {
    hideTablePortraitPreview(event);
    if (event.target instanceof Element && event.target.matches('.character-card') && !event.target.contains(event.relatedTarget)) setPortraitPlaybackActive(event.target, false);
  }, true);
  installReorderDelegation();
}

function handleDelegatedClick(event) {
  if (!(event.target instanceof Element)) return;
  if (state.liveLinkConsentPending && !['live-link-accept', 'live-link-decline'].includes(event.target.closest('[data-action]')?.dataset.action)) return;
  const removeButton = event.target.closest('[data-remove-comparison]');
  if (removeButton) {
    event.stopPropagation();
    return removeComparison(removeButton.dataset.removeComparison);
  }
  const comparisonVariant = event.target.closest('[data-compare-variant]');
  if (comparisonVariant) {
    event.stopPropagation();
    return setComparisonVariant(comparisonVariant.dataset.compareVariant, Number(comparisonVariant.dataset.variantIndex));
  }
  const comparisonTab = event.target.closest('[data-comparison-tab]');
  if (comparisonTab) {
    event.stopPropagation();
    return setComparisonTab(comparisonTab.dataset.comparisonTab);
  }
  const comparisonZoom = event.target.closest('[data-compare-zoom]');
  if (comparisonZoom) {
    event.stopPropagation();
    return changeComparisonZoom(Number(comparisonZoom.dataset.compareZoom));
  }
  if (state.galleryBatchMode && !event.target.closest('.collection-nav, .context-menu, .modal-backdrop, .comparison-tray')) {
    cancelGalleryBatchSelection(false);
    syncGalleryBatchSelection();
  }
  const favoriteButton = event.target.closest('[data-action="favorite"]');
  if (favoriteButton) {
    event.stopPropagation();
    state.activeMenu = null;
    if (state.batchMode) return;
    return toggleFavorite(favoriteButton.closest('[data-character-id]')?.dataset.characterId || state.activeId);
  }
  const captureSource = event.target.closest('[data-capture-source]');
  if (captureSource) return void selectLiveCaptureSource(captureSource.dataset.captureSource);
  const cycleButton = event.target.closest('[data-cycle-portrait]');
  if (cycleButton) {
    event.stopPropagation();
    if (state.batchMode) return;
    return void cycleCardPortrait(cycleButton.closest('[data-character-id]')?.dataset.characterId, Number(cycleButton.dataset.cyclePortrait));
  }
  const moreButton = event.target.closest('[data-action="more"]');
  if (moreButton) {
    event.stopPropagation();
    if (state.batchMode) return;
    const characterId = moreButton.closest('[data-character-id]')?.dataset.characterId || state.activeId;
    bindCharacterGallery(characterId);
    resetSelection(characterId);
    render('selection');
    return showManageModal();
  }
  const contextActionButton = event.target.closest('[data-context-action]');
  if (contextActionButton) {
    event.stopPropagation();
    return void handleContextAction(contextActionButton.dataset.contextAction);
  }
  const menuButton = event.target.closest('[data-menu]');
  if (menuButton) {
    event.stopPropagation();
    if (state.contextMenu) { state.contextMenu = null; render('context'); }
    state.activeMenu = state.activeMenu === menuButton.dataset.menu ? null : menuButton.dataset.menu;
    return render('chrome');
  }
  const variantButton = event.target.closest('[data-variant]');
  if (variantButton) {
    event.stopPropagation();
    state.focusContext = 'variant';
    state.selectedVariantIndex = Number(variantButton.dataset.variant);
    render('selection');
    return focusWithoutScroll(document.querySelector(`[data-variant="${state.selectedVariantIndex}"]`));
  }
  const sortButton = event.target.closest('[data-sort]');
  if (sortButton) return void setSortMode(sortButton.dataset.sort);
  const dnaFilterButton = event.target.closest('[data-dna-filter]');
  if (dnaFilterButton) {
    state.filters.dna = dnaFilterButton.dataset.dnaFilter;
    return render();
  }
  const filterButton = event.target.closest('[data-filter]');
  if (filterButton) {
    const filter = filterButton.dataset.filter;
    if (filter === 'all') { activateAllCharacters(); return render(); }
    if (filter === 'favorites') state.filters.favorites = !state.filters.favorites;
    state.filterPanelOpen = false;
    return render();
  }
  const galleryButton = event.target.closest('[data-gallery]');
  if (galleryButton) {
    if (state.galleryBatchMode || event.ctrlKey || event.metaKey) return toggleGalleryBatchSelection(galleryButton.dataset.gallery, event.ctrlKey || event.metaKey);
    activateGallery(galleryButton.dataset.gallery);
    state.focusContext = 'collection';
    return render();
  }
  const viewButton = event.target.closest('[data-view]');
  if (viewButton) {
    state.view = viewButton.dataset.view;
    state.visibleLimit = 48;
    return render();
  }
  const appearanceSwatch = event.target.closest('[data-appearance-color]');
  if (appearanceSwatch) {
    return updateAppearanceSelection(
      appearanceSwatch.closest('[data-appearance-field]')?.dataset.appearanceField,
      appearanceSwatch.dataset.appearanceColor,
    );
  }
  const captureNumberStep = event.target.closest('[data-capture-number-step]');
  if (captureNumberStep) {
    const target = captureNumberStep.dataset.captureNumberTarget;
    const input = target === 'capture-loop-search-seconds'
      ? document.querySelector(`#${target}`)
      : document.querySelector(`[data-capture-coordinate="${target}"]`);
    if (!input || input.disabled) return;
    if (captureNumberStep.dataset.captureNumberStep === '1') input.stepUp(); else input.stepDown();
    input.dispatchEvent(new Event('input', { bubbles: true }));
    input.dispatchEvent(new Event('change', { bubbles: true }));
    input.focus({ preventScroll: true });
    return;
  }
  const quickTab = event.target.closest('[data-quick-tab]');
  if (quickTab) {
    state.quickTab = quickTab.dataset.quickTab;
    render('selection');
    return focusWithoutScroll(app.querySelector(`[data-quick-tab="${state.quickTab}"]`));
  }
  if (event.target.classList.contains('quick-overlay')) return closeQuickLook();
  const actionButton = event.target.closest('[data-action]');
  if (actionButton) return action(actionButton.dataset.action);
  const characterElement = event.target.closest('[data-character-id]');
  if (characterElement) return selectCharacterElement(characterElement, event);
  const blankArchiveSpace = event.target.classList.contains('main-content')
    || event.target.classList.contains('card-grid')
    || event.target.classList.contains('table-view');
  if (blankArchiveSpace && state.activeId) closeQuickLook();
}

function selectCharacterElement(element, event) {
  if (state.batchMode || event.ctrlKey || event.metaKey) return toggleBatchSelection(element.dataset.characterId, event.ctrlKey || event.metaKey);
  quickLookReturnId = element.dataset.characterId;
  bindCharacterGallery(element.dataset.characterId);
  resetSelection(element.dataset.characterId);
  render('selection');
  focusWithoutScroll(app.querySelector('.quick-sheet [data-action="close-inspector"]'));
}

function startInlineGalleryRename() {
  const gallery = getGallery();
  if (!gallery || state.preview || state.allGalleries) return;
  state.galleryRenameSource = gallery.name;
  render();
  const input = app.querySelector('#gallery-name-input');
  focusWithoutScroll(input);
  input?.setSelectionRange(input.value.length, input.value.length);
}

function startInlineCharacterNameRename() {
  const character = getActiveCharacter();
  if (!character || state.preview) return;
  state.characterNameRenameSource = character.id;
  render('selection');
  const input = app.querySelector('#character-name-input');
  focusWithoutScroll(input);
  input?.setSelectionRange(input.value.length, input.value.length);
}

async function finishInlineCharacterNameRename(input) {
  if (!input || input.dataset.finished === 'true') return;
  input.dataset.finished = 'true';
  const characterId = state.characterNameRenameSource;
  const character = getActiveCharacter();
  if (!character || character.id !== characterId) { state.characterNameRenameSource = null; render('selection'); return; }
  const value = input.value.trim();
  const restoreFocus = () => focusWithoutScroll(app.querySelector('[data-action="edit-character-name"]'));
  if (input.dataset.cancelled === 'true' || value === character.name) {
    state.characterNameRenameSource = null;
    render('selection');
    restoreFocus();
    return;
  }
  if (!value) {
    delete input.dataset.finished;
    showToast('Character name cannot be empty.', 'info');
    focusWithoutScroll(input);
    input.select();
    return;
  }
  const previousName = character.name;
  const previousModified = character.modified;
  character.name = value;
  character.modified = Date.now();
  state.characterNameRenameSource = null;
  render('selection');
  if (!(await saveLibrary())) {
    character.name = previousName;
    character.modified = previousModified;
    render('selection');
    restoreFocus();
    return;
  }
  showToast('Character record renamed.', 'success');
  restoreFocus();
}

async function finishInlineGalleryRename(input) {
  if (!input || input.dataset.finished === 'true') return;
  input.dataset.finished = 'true';
  const sourceName = state.galleryRenameSource;
  const gallery = state.galleries.find((item) => item.name === sourceName);
  const restoreFocus = input.dataset.restoreFocus === 'true';
  const focusTitle = () => { if (restoreFocus) focusWithoutScroll(app.querySelector('[data-action="edit-gallery-title"]')); };
  if (!gallery) { state.galleryRenameSource = null; render(); return; }
  const value = input.value.trim();
  if (input.dataset.cancelled === 'true' || value === gallery.name) {
    state.galleryRenameSource = null;
    render();
    focusTitle();
    return;
  }
  if (!value || value.length > MAX_COLLECTION_NAME_LENGTH || state.galleries.some((item) => item !== gallery && item.name.toLowerCase() === value.toLowerCase())) {
    delete input.dataset.finished;
    showToast(!value ? 'Collection name cannot be empty.' : value.length > MAX_COLLECTION_NAME_LENGTH ? `Collection names cannot exceed ${MAX_COLLECTION_NAME_LENGTH} characters.` : 'A collection with that name already exists.', 'info');
    focusWithoutScroll(input);
    input.select();
    return;
  }
  const previousModified = gallery.modified;
  gallery.name = value;
  gallery.modified = Date.now();
  if (state.activeGallery === sourceName) state.activeGallery = value;
  state.galleryRenameSource = null;
  render();
  if (!(await saveLibrary())) {
    gallery.name = sourceName;
    gallery.modified = previousModified;
    if (state.activeGallery === value) state.activeGallery = sourceName;
    render();
    focusTitle();
    return;
  }
  showToast('Collection renamed.', 'success');
  focusTitle();
}

function activateGallery(name) {
  if (state.allGalleries || state.activeGallery !== name) pendingLibraryTransition = captureLibraryMotion();
  state.allGalleries = false;
  state.activeGallery = name;
  state.visibleLimit = 48;
  resetSelection();
  clearFilters(false);
  state.filterPanelOpen = false;
  state.sort = gallerySortMode();
  cancelBatchSelection(false);
  cancelGalleryBatchSelection(false);
}

function activateAllCharacters() {
  if (!state.allGalleries) pendingLibraryTransition = captureLibraryMotion();
  state.allGalleries = true;
  state.visibleLimit = 48;
  resetSelection();
  clearFilters(false);
  state.filterPanelOpen = false;
  state.sort = 'recent';
  cancelBatchSelection(false);
  cancelGalleryBatchSelection(false);
}

function handleDelegatedContextMenu(event) {
  if (!(event.target instanceof Element)) return;
  const characterElement = event.target.closest('[data-character-id]');
  if (characterElement) {
    if (state.preview) return;
    event.preventDefault();
    if (state.batchMode) {
      if (!state.selectedCharacterIds.has(characterElement.dataset.characterId)) {
        state.selectedCharacterIds.clear();
        state.selectedCharacterIds.add(characterElement.dataset.characterId);
      }
      return openContextMenu(event, { type: 'batch', ids: [...state.selectedCharacterIds] });
    }
    const originGallery = { activeGallery: state.activeGallery, allGalleries: state.allGalleries };
    bindCharacterGallery(characterElement.dataset.characterId);
    return openContextMenu(event, { type: 'character', id: characterElement.dataset.characterId, originGallery });
  }
  const galleryButton = event.target.closest('[data-gallery]');
  if (galleryButton) {
    if (state.preview) return;
    event.preventDefault();
    if (state.galleryBatchMode) {
      if (!state.selectedGalleryNames.has(galleryButton.dataset.gallery)) {
        state.selectedGalleryNames.clear();
        state.selectedGalleryNames.add(galleryButton.dataset.gallery);
      }
      return openContextMenu(event, { type: 'gallery-batch', names: [...state.selectedGalleryNames] });
    }
    activateGallery(galleryButton.dataset.gallery);
    state.focusContext = 'collection';
    openContextMenu(event, { type: 'collection', name: galleryButton.dataset.gallery });
  }
}

function handleDelegatedKeydown(event) {
  if (!(event.target instanceof Element)) return;
  if (trapAppearanceFocus(event)) return;
  if (trapLiveCaptureFocus(event)) return;
  if (trapQuickLookFocus(event)) return;
  const sortButton = event.target.closest('[data-sort]');
  if (sortButton) {
    if (!['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key)) return;
    event.preventDefault();
    const options = [...document.querySelectorAll('[data-sort]')];
    const index = options.indexOf(sortButton);
    const next = event.key === 'Home' ? 0
      : event.key === 'End' ? options.length - 1
        : (index + (event.key === 'ArrowDown' ? 1 : -1) + options.length) % options.length;
    return options[next]?.focus();
  }
  if (event.target.id === 'gallery-name-input') {
    if (!['Enter', 'Escape'].includes(event.key) || event.isComposing) return;
    event.preventDefault();
    event.stopPropagation();
    event.target.dataset.restoreFocus = 'true';
    if (event.key === 'Escape') event.target.dataset.cancelled = 'true';
    event.target.blur();
    return;
  }
  if (event.target.id === 'character-name-input') {
    if (!['Enter', 'Escape'].includes(event.key) || event.isComposing) return;
    event.preventDefault();
    event.stopPropagation();
    if (event.key === 'Escape') event.target.dataset.cancelled = 'true';
    event.target.blur();
    return;
  }
  if (event.target.id === 'character-title') {
    const titleInput = event.target;
    if (event.key === 'Enter') { event.preventDefault(); titleInput.blur(); }
    if (event.key === 'Escape') { event.preventDefault(); titleInput.value = getActiveCharacter()?.title || ''; titleInput.blur(); }
    return;
  }
  if (event.key !== 'Enter') return;
  const characterElement = event.target.closest('[data-character-id]');
  if (characterElement) selectCharacterElement(characterElement, event);
}

function handleDelegatedInput(event) {
  const target = event.target;
  if (target.matches?.('[data-appearance-custom]')) {
    return updateAppearanceSelection(target.dataset.appearanceCustom, target.value);
  }
  if (target.id === 'collection-search-input') {
    state.galleryQuery = target.value;
    return render();
  }
  if (target.id === 'search-input') {
    state.query = target.value;
    state.visibleLimit = 48;
    return render();
  }
  if (target.id === 'dna-input') {
    updateDnaCount();
    return recordDnaHistory(target.value);
  }
  if (target.matches?.('[data-capture-coordinate]')) return updateLiveCaptureCoordinate(target.dataset.captureCoordinate, target.value);
  if (target.id === 'capture-loop-search-seconds') return setLiveCaptureLoopSearchSeconds(target.value);
  if (target.id === 'note-input') updateNoteHighlights(target);
}

function handleDelegatedChange(event) {
  const target = event.target;
  if (target.id === 'character-title') return void saveCharacterTitle(target.value);
  if (target.matches?.('[data-capture-coordinate]')) {
    const committed = updateLiveCaptureCoordinate(target.dataset.captureCoordinate, target.value);
    if (committed !== null) target.value = String(committed);
    return;
  }
  if (target.id === 'capture-shortcut') return setLiveCaptureShortcut(target.value);
  if (target.id === 'capture-loop-search-seconds') {
    const seconds = setLiveCaptureLoopSearchSeconds(target.value);
    target.value = String(seconds);
    return;
  }
  if (target.matches?.('[data-favorite-filter]')) {
    state.filters.favorites = target.checked;
    return render();
  }
  if (target.matches?.('[data-filter-tag]')) {
    const tag = target.value.toLowerCase();
    if (target.checked) state.filters.tags.add(tag); else state.filters.tags.delete(tag);
    render();
  }
}

function openContextMenu(event, target) {
  const hadSortMenu = state.sortMenuOpen;
  state.activeMenu = null;
  state.sortMenuOpen = false;
  state.contextMenu = {
    ...target,
    x: Math.max(8, Math.min(event.clientX, window.innerWidth - 218)),
    y: Math.max(8, Math.min(event.clientY, window.innerHeight - (target.type === 'collection' ? 204 : target.type === 'batch' || target.type === 'gallery-batch' ? 112 : 414))),
  };
  if (target.type === 'character' && !hadSortMenu) {
    render('chrome');
    render('context');
  } else render();
}

function showTablePortraitPreview(event) {
  if (!(event.target instanceof Element) || !event.target.matches('.table-avatar')) return;
  const avatar = event.target;
  const preview = avatar.querySelector('.table-portrait-preview');
  if (!preview) return;
  const anchor = avatar.getBoundingClientRect();
  const width = preview.offsetWidth;
  const height = preview.offsetHeight;
  const right = anchor.right + 14;
  const left = right + width <= window.innerWidth - 12 ? right : Math.max(12, anchor.left - width - 14);
  const top = Math.max(46, Math.min(anchor.top + anchor.height / 2 - height / 2, window.innerHeight - height - 12));
  preview.style.left = `${left}px`;
  preview.style.top = `${top}px`;
  preview.classList.add('visible');
  setPortraitPlaybackActive(preview, true);
}

function hideTablePortraitPreview(event) {
  if (!(event.target instanceof Element) || !event.target.matches('.table-avatar')) return;
  const preview = event.target.querySelector('.table-portrait-preview');
  preview?.classList.remove('visible');
  setPortraitPlaybackActive(preview, false);
}

async function handleContextAction(actionName) {
  const menu = state.contextMenu;
  state.contextMenu = null;
  if (!menu) return;
  render('context');
  if (menu.type === 'collection') {
    state.activeGallery = menu.name;
    if (actionName === 'rename') return showRenameGalleryModal();
    if (actionName === 'duplicate') return duplicateActiveGallery();
    if (actionName === 'batch-select') return startGalleryBatchSelection(menu.name);
    if (actionName === 'delete') return showDeleteGalleryConfirmation();
  }
  if (menu.type === 'gallery-batch') {
    if (actionName === 'delete-selected-galleries') return showGalleryBatchDeleteConfirmation();
    if (actionName === 'cancel-gallery-batch') return cancelGalleryBatchSelection();
  }
  if (menu.type === 'character') {
    if (actionName === 'compare') {
      if (menu.originGallery) {
        state.activeGallery = menu.originGallery.activeGallery;
        state.allGalleries = menu.originGallery.allGalleries;
      }
      if (!getActiveCharacter()) resetSelection();
      render('selection');
      toggleComparison(menu.id);
      return;
    }
    bindCharacterGallery(menu.id);
    state.activeId = menu.id;
    state.focusContext = 'character';
    state.selectedVariantIndex = null;
    if (actionName === 'manage') return showManageModal();
    if (actionName === 'customize-appearance') return showCharacterAppearanceModal();
    if (actionName === 'favorite') return toggleFavorite(menu.id);
    if (actionName === 'copy-dna') return copyDna();
    if (actionName === 'paste-dna') return pasteDnaFromClipboard();
    if (actionName === 'transfer') return showTransferCharacterModal([menu.id]);
    if (actionName === 'duplicate') return duplicateSelectedCharacter();
    if (actionName === 'delete') return showDeleteConfirmation();
  }
  if (menu.type === 'batch') {
    if (actionName === 'transfer') return showTransferCharacterModal(menu.ids);
    if (actionName === 'delete-batch') return showBatchDeleteConfirmation();
  }
  render();
}

const REORDERABLE_LISTS = [
  {
    containerSelector: '.card-grid',
    itemSelector: '.character-card',
    /* Every visible record has a slot, but only the loaded batches are real cards. */
    slotSelector: '.character-card, .card-placeholder',
    /* A full last row has no free place left, so the empty space below it means the end as well.
       The dock and the comparison bar lie over that space and take no cards. */
    belowSelector: '.main-content, .archive-footer, .archive-footer *',
    key: (item) => item.dataset.characterId,
    keys: () => visibleCharacters().map((character) => character.id),
    shownKeys: (keys) => [...keys],
    canStart: (event) => !event.target.closest('button'),
    insertAfter: (event, dragged, target) => {
      const targetRect = target.getBoundingClientRect();
      const draggedRect = dragged.getBoundingClientRect();
      const sameRow = Math.abs(draggedRect.top - targetRect.top) < targetRect.height / 2;
      /* In the gap beside a card, only its left or right side can be meant. */
      const beside = event.clientX < targetRect.left || event.clientX > targetRect.right;
      return sameRow || beside ? event.clientX > targetRect.left + targetRect.width / 2 : event.clientY > targetRect.top + targetRect.height / 2;
    },
    commit: (order, id) => {
      /* Only the loaded batches are drawn as cards. The dropped one stays a card wherever it lands. */
      state.visibleLimit = Math.max(state.visibleLimit, order.indexOf(id) + 1);
      return saveCustomCardOrder(order);
    },
  },
  {
    containerSelector: '.collection-nav',
    itemSelector: '.collection-item',
    slotSelector: '.collection-item',
    key: (item) => item.dataset.gallery,
    keys: () => state.galleries.map((gallery) => gallery.name),
    /* The sidebar search leaves the other collections out of the list entirely. */
    shownKeys: (keys, slots) => keys.filter((name) => slots.some((slot) => slot.dataset.gallery === name)),
    canStart: () => true,
    onStart: () => { state.contextMenu = null; },
    insertAfter: (event, _dragged, target) => {
      const rect = target.getBoundingClientRect();
      return event.clientY > rect.top + rect.height / 2;
    },
    commit: (order) => saveCollectionOrder(order),
  },
];

let reorderSession = null;

/* Read only the new position from the page: it can hold placeholders, or just the
   collections that match a search. Moving that one key within the complete list keeps
   everything else in order. Returns null when the item was dropped where it started. */
function droppedOrder({ config, container, item }) {
  const order = config.keys();
  const slots = [...container.querySelectorAll(config.slotSelector)];
  const shown = config.shownKeys(order, slots);
  const moved = config.key(item);
  const from = shown.indexOf(moved);
  const to = slots.indexOf(item);
  if (from < 0 || from === to) return null;
  shown.splice(from, 1);
  order.splice(order.indexOf(moved), 1);
  const next = shown[to];
  order.splice(next === undefined ? order.indexOf(shown.at(-1)) + 1 : order.indexOf(next), 0, moved);
  return order;
}

/* The pointer can rest in the gap between two cards, and placeholders are invisible and
   inert, so the event's own target is not always a slot. The nearest one counts then.
   Null means past the last slot: the end of the list. */
function reorderTarget(event, { config, container }) {
  const direct = event.target.closest(config.itemSelector);
  if (direct) return direct;
  const { clientX, clientY } = event;
  const slots = [...container.querySelectorAll(config.slotSelector)];
  const last = slots.at(-1).getBoundingClientRect();
  if (clientY > last.bottom || (clientY >= last.top && clientX > last.right)) return null;
  let nearest = null;
  let shortest = Infinity;
  for (const slot of slots) {
    const rect = slot.getBoundingClientRect();
    const distance = Math.hypot(
      Math.max(rect.left - clientX, 0, clientX - rect.right),
      Math.max(rect.top - clientY, 0, clientY - rect.bottom),
    );
    if (distance < shortest) { nearest = slot; shortest = distance; }
  }
  return nearest;
}

function overReorderList(event) {
  if (!reorderSession || !(event.target instanceof Element)) return false;
  const { config, container } = reorderSession;
  if (event.target.closest(config.containerSelector) === container) return true;
  return Boolean(config.belowSelector && event.target.matches(config.belowSelector))
    && event.clientY > container.getBoundingClientRect().bottom;
}

/* A redraw in the middle of a drag, such as portraits that finish loading, returns every
   card to its saved place. Showing the move again keeps the drop what the user sees. */
function resumeReorder() {
  if (!reorderSession || reorderSession.committed) return;
  const { config, container, item, slot } = reorderSession;
  if (item.parentElement !== container) return;
  container.classList.add('is-reordering');
  item.classList.add('dragging');
  if (slot === null) return;
  const others = [...container.querySelectorAll(config.slotSelector)].filter((other) => other !== item);
  container.insertBefore(item, others[slot] || null);
}

function endReorder() {
  if (!reorderSession) return;
  const { config, container, item, committed } = reorderSession;
  const previousRects = committed ? null : captureReorderMotion(container, config.itemSelector);
  container.classList.remove('is-reordering');
  item.classList.remove('dragging', 'settling');
  reorderSession = null;
  if (!committed) {
    const key = config.key(item);
    render();
    const nextContainer = app.querySelector(config.containerSelector);
    const nextItem = [...(nextContainer?.querySelectorAll(config.itemSelector) || [])].find((candidate) => config.key(candidate) === key);
    animateReorderSiblings(nextContainer, nextItem, previousRects);
    animateReorderSettle(nextItem, previousRects?.get(item));
  }
}

function installReorderDelegation() {
  app.addEventListener('dragstart', (event) => {
    if (!(event.target instanceof Element)) return;
    for (const config of REORDERABLE_LISTS) {
      const item = event.target.closest(`${config.itemSelector}[draggable="true"]`);
      const container = item?.closest(config.containerSelector);
      if (!item || !container) continue;
      if (container.querySelectorAll(`${config.itemSelector}[draggable="true"]`).length < 2) return;
      if (!config.canStart(event)) { event.preventDefault(); return; }
      reorderSession = { config, container, item, slot: null, committed: false };
      /* On the item itself: a redraw can take it off the page, and its dragend then never
         reaches the app. The unfinished move would take over the next drag, even of a file. */
      item.addEventListener('dragend', endReorder, { once: true });
      config.onStart?.(item);
      event.dataTransfer.effectAllowed = 'move';
      event.dataTransfer.setData('text/plain', config.key(item));
      container.classList.add('is-reordering');
      requestAnimationFrame(() => { if (reorderSession?.item === item) item.classList.add('dragging'); });
      return;
    }
  });

  /* The other cards slide under a resting pointer. Until the next dragover the browser asks
     only here whether a drop is welcome, and cancels one released in that moment otherwise. */
  app.addEventListener('dragenter', (event) => {
    if (overReorderList(event)) event.preventDefault();
  });

  app.addEventListener('dragover', (event) => {
    if (!overReorderList(event)) return;
    const { config, container, item } = reorderSession;
    event.preventDefault();
    event.dataTransfer.dropEffect = 'move';
    const target = reorderTarget(event, reorderSession);
    if (target === item) return;
    const next = target && config.insertAfter(event, item, target) ? target.nextElementSibling : target;
    if (next === item || next === item.nextElementSibling) return;
    const previousRects = captureReorderMotion(container, config.itemSelector);
    container.insertBefore(item, next);
    reorderSession.slot = [...container.querySelectorAll(config.slotSelector)].indexOf(item);
    animateReorderSiblings(container, item, previousRects);
  });

  app.addEventListener('drop', (event) => {
    if (!overReorderList(event)) return;
    const { config, item } = reorderSession;
    event.preventDefault();
    /* Dragover already moved the item to where the user sees it. Save exactly that. */
    const order = droppedOrder(reorderSession);
    if (order) {
      reorderSession.committed = true;
      item.classList.remove('dragging');
      item.classList.add('settling');
      animateReorderSettle(item);
      config.commit(order, config.key(item));
    }
  });
}

async function saveCollectionOrder(orderedNames) {
  /* Every collection moves exactly once. A plain lookup by name would save one of two equal
     names twice and lose the other. */
  const waiting = [...state.galleries];
  const ordered = [];
  for (const name of orderedNames) {
    const index = waiting.findIndex((gallery) => gallery.name === name);
    if (index < 0) return;
    ordered.push(...waiting.splice(index, 1));
  }
  if (waiting.length) return;
  state.galleries = ordered;
  render();
  if (await saveLibrary()) {
    focusWithoutScroll(document.querySelector(`[data-gallery="${CSS.escape(state.activeGallery)}"]`));
    showToast('Collection order saved.', 'success');
  }
}

async function setSortMode(mode) {
  const gallery = getGallery();
  state.sort = isSortMode(mode) && (!state.allGalleries || mode !== 'custom') ? mode : 'recent';
  state.sortMenuOpen = false;
  if (!state.allGalleries && gallery && !state.preview) gallery.sortMode = state.sort;
  render();
  if (!state.allGalleries && !state.preview) await saveLibrary();
}

async function saveCustomCardOrder(orderedIds) {
  if (state.allGalleries) return;
  const gallery = getGallery();
  if (!gallery || orderedIds.length < 2) return;
  const visibleIds = new Set(orderedIds);
  const charactersById = new Map(gallery.characters.map((character) => [character.id, character]));
  let visibleIndex = 0;
  gallery.characters = gallery.characters.map((character) => (
    visibleIds.has(character.id) ? charactersById.get(orderedIds[visibleIndex++]) : character
  ));
  gallery.sortMode = 'custom';
  state.sort = 'custom';
  render();
  if (await saveLibrary()) {
    restoreSelectionFocus();
    showToast('Custom order saved.', 'success');
  }
}

async function cycleCardPortrait(characterId, delta) {
  bindCharacterGallery(characterId);
  const character = getCharacters().find((item) => item.id === characterId);
  const count = character?.images?.length || 0;
  if (!character || count < 2) return;
  character.coverIndex = (coverVariantIndex(character) + delta + count) % count;
  state.activeId = character.id;
  state.focusContext = 'character';
  state.selectedVariantIndex = null;
  render();
  await saveLibrary();
  restoreSelectionFocus();
}

function toggleFavorite(id) {
  if (!id) return;
  state.favorites.has(id) ? state.favorites.delete(id) : state.favorites.add(id);
  localStorage.setItem('ck3-favorites', JSON.stringify([...state.favorites])); render();
}

async function saveCharacterTitle(value) {
  const character = getActiveCharacter();
  if (!character) return;
  const title = value.trim();
  if (character.title === title) return;
  character.title = title;
  character.modified = Date.now();
  if (await saveLibrary()) showToast(title ? 'Character title saved.' : 'Character title removed.', 'success');
}

function startBatchSelection() {
  if (state.allGalleries || state.preview || !visibleCharacters().length) return;
  const dockMotion = captureCommandDockMotion();
  state.batchMode = true;
  state.selectedCharacterIds.clear();
  state.filterPanelOpen = false;
  state.sortMenuOpen = false;
  cancelGalleryBatchSelection(false);
  state.activeId = null;
  state.focusContext = 'character';
  state.selectedVariantIndex = null;
  render();
  animateCommandDockMotion(dockMotion);
}

function cancelBatchSelection(shouldRender = true) {
  const dockMotion = shouldRender ? captureCommandDockMotion() : null;
  state.batchMode = false;
  state.selectedCharacterIds.clear();
  if (shouldRender) {
    render();
    animateCommandDockMotion(dockMotion);
  }
}

function startGalleryBatchSelection(name) {
  if (state.preview || !state.galleries.some((gallery) => gallery.name === name)) return;
  state.galleryBatchMode = true;
  state.selectedGalleryNames.clear();
  state.selectedGalleryNames.add(name);
  resetSelection();
  state.focusContext = 'collection';
  cancelBatchSelection(false);
  render();
}

function cancelGalleryBatchSelection(shouldRender = true) {
  state.galleryBatchMode = false;
  state.selectedGalleryNames.clear();
  if (shouldRender) render();
}

function toggleGalleryBatchSelection(name, allowStart = false) {
  if (state.preview || !state.galleries.some((gallery) => gallery.name === name)) return;
  if (!state.galleryBatchMode) {
    if (!allowStart) return;
    state.galleryBatchMode = true;
    state.selectedGalleryNames.clear();
    resetSelection();
    state.focusContext = 'collection';
    cancelBatchSelection(false);
  }
  state.selectedGalleryNames.has(name) ? state.selectedGalleryNames.delete(name) : state.selectedGalleryNames.add(name);
  render();
}

function syncGalleryBatchSelection() {
  const label = app.querySelector('.nav-heading .nav-label');
  let count = label?.querySelector('.collection-batch-count');
  if (state.galleryBatchMode && state.selectedGalleryNames.size) {
    if (!count) {
      count = document.createElement('span');
      count.className = 'collection-batch-count';
      label.appendChild(count);
    }
    count.textContent = String(state.selectedGalleryNames.size);
  } else count?.remove();
  app.querySelectorAll('.collection-item').forEach((item) => {
    const selected = state.galleryBatchMode && state.selectedGalleryNames.has(item.dataset.gallery);
    item.classList.toggle('batch-selected', selected);
    item.setAttribute('aria-pressed', String(selected));
  });
}

function toggleBatchSelection(id, allowStart = false) {
  if (!id || state.allGalleries || state.preview) return;
  const dockMotion = captureCommandDockMotion();
  if (!state.batchMode) {
    if (!allowStart) return;
    const activeId = state.activeId;
    state.batchMode = true;
    state.selectedCharacterIds.clear();
    cancelGalleryBatchSelection(false);
    if (activeId) state.selectedCharacterIds.add(activeId);
    state.activeId = null;
    state.focusContext = 'character';
    state.selectedVariantIndex = null;
  }
  state.selectedCharacterIds.has(id) ? state.selectedCharacterIds.delete(id) : state.selectedCharacterIds.add(id);
  render();
  animateCommandDockMotion(dockMotion);
  focusWithoutScroll(document.querySelector(`[data-character-id="${CSS.escape(id)}"]`));
}

function selectAllVisibleCharacters() {
  if (!state.batchMode) return;
  const visibleIds = visibleCharacters().slice(0, state.visibleLimit || 48).map((character) => character.id);
  const allSelected = visibleIds.every((id) => state.selectedCharacterIds.has(id));
  visibleIds.forEach((id) => allSelected ? state.selectedCharacterIds.delete(id) : state.selectedCharacterIds.add(id));
  render();
}

function restoreSelectionFocus() {
  if (state.focusContext === 'variant' && state.selectedVariantIndex !== null) {
    focusWithoutScroll(document.querySelector(`[data-variant="${state.selectedVariantIndex}"]`));
    return;
  }
  if (state.activeId) {
    focusWithoutScroll(document.querySelector(`[data-character-id="${CSS.escape(state.activeId)}"]`));
  }
}

function saveLibraryWithToast() {
  return saveLibrary()
    .then((saved) => { if (saved) showToast('Archive saved.', 'success'); })
    .catch((error) => showToast(readableError(error, 'The archive could not be saved.'), 'info'));
}

function action(name) {
  if (state.liveLinkConsentPending && !['live-link-accept', 'live-link-decline'].includes(name)) return;
  if (name === 'live-link-accept') return setLiveGameLinkChoice(true);
  if (name === 'live-link-decline') return setLiveGameLinkChoice(false);
  const hadActiveMenu = Boolean(state.activeMenu);
  state.activeMenu = null;
  if (hadActiveMenu) render('chrome');
  if (state.allGalleries && ['new-character', 'rename-gallery', 'delete-gallery', 'export'].includes(name)) {
    activateGallery(state.activeGallery);
    render();
  }
  if (name === 'new-character') return showCharacterModal();
  if (name === 'new-gallery') return showGalleryModal();
  if (name === 'edit-gallery-title') return startInlineGalleryRename();
  if (name === 'edit-character-name') return startInlineCharacterNameRename();
  if (name === 'rename-gallery') return showRenameGalleryModal();
  if (name === 'delete-gallery') return showDeleteGalleryConfirmation();
  if (name === 'batch-select') return startBatchSelection();
  if (name === 'cancel-batch') return cancelBatchSelection();
  if (name === 'select-all-visible') return selectAllVisibleCharacters();
  if (name === 'delete-batch') return showBatchDeleteConfirmation();
  if (name === 'expand-comparison') {
    if (comparisonRecords().length < 2) return;
    state.comparisonExpanded = true;
    renderComparison();
    focusWithoutScroll(app.querySelector('[data-action="collapse-comparison"]'));
    return;
  }
  if (name === 'collapse-comparison') return collapseComparison();
  if (name === 'clear-comparison') return clearComparison();
  if (name === 'close-inspector') return closeQuickLook();
  if (name === 'previous-character') return navigateQuickLook(-1);
  if (name === 'next-character') return navigateQuickLook(1);
  if (name === 'copy-dna') return copyDna();
  if (name === 'open-dna') return showDnaModal();
  if (name === 'undo-dna') return undoDnaChange();
  if (name === 'redo-dna') return redoDnaChange();
  if (name === 'paste-portrait') return pasteClipboardPortrait();
  if (name === 'edit-note') return showNoteModal();
  if (name === 'manage-record') return showManageModal();
  if (name === 'focus-search') { render(); document.querySelector('#search-input')?.focus(); return; }
  if (name === 'help-hint') return render();
  if (name === 'toggle-game-dock') return setGameDockEnabled(!state.gameDockPreferences?.enabled);
  if (name === 'toggle-live-link') return setLiveGameLinkEnabled(!state.gameDockPreferences?.liveLink?.enabled);
  if (name === 'game-dock-help') return showGameDockHelp();
  if (name === 'view-cards') { state.view = 'cards'; state.visibleLimit = 48; return render(); }
  if (name === 'view-compact') { state.view = 'compact'; state.visibleLimit = 48; return render(); }
  if (name === 'view-table') { state.view = 'table'; state.visibleLimit = 48; return render(); }
  if (name === 'toggle-living') {
    state.livingContact = !state.livingContact;
    localStorage.setItem('ck3-living-contact', String(state.livingContact));
    render();
    focusWithoutScroll(app.querySelector('[data-action="toggle-living"]'));
    return;
  }
  if (name === 'clear-gallery-search') { state.galleryQuery = ''; render(); document.querySelector('#collection-search-input')?.focus(); return; }
  if (name === 'toggle-sidebar') { document.querySelector('.sidebar')?.classList.toggle('is-open'); return; }
  if (name === 'open-folder') return desktop?.openFolder(state.dataDirectory).catch((error) => {
    showToast(readableError(error, 'The archive folder could not be opened.'), 'info');
  });
  if (name === 'save-library') return saveLibraryWithToast();
  if (name === 'exit') return desktop?.quit();
  if (name === 'duplicate-shortcut') return duplicateSelectedCharacter();
  if (name === 'add-variant') return chooseImage();
  if (name === 'capture-live-portrait') return showLiveCaptureModal();
  if (name === 'import') return importCollection();
  if (name === 'export') return exportCollection();
  if (name === 'filters') { state.sortMenuOpen = false; state.filterPanelOpen = !state.filterPanelOpen; return render(); }
  if (name === 'sort-menu') {
    state.filterPanelOpen = false;
    state.sortMenuOpen = !state.sortMenuOpen;
    render();
    if (state.sortMenuOpen) document.querySelector('[data-sort][aria-selected="true"]')?.focus();
    return;
  }
  if (name === 'close-filters') { state.filterPanelOpen = false; return render(); }
  if (name === 'clear-filters') return clearFilters();
  if (name === 'clear-search') { state.query = ''; clearFilters(false); state.filterPanelOpen = false; render(); }
  if (name === 'open-library') return openLibrary();
  if (name === 'start-blank') { leavePreviewLibrary(); clearFilters(false); state.filterPanelOpen = false; cancelBatchSelection(false); render(); }
}

function showToast(message, type = 'success') {
  document.querySelector('.toast')?.remove();
  const toast = document.createElement('div'); toast.className = `toast ${type}`; toast.innerHTML = `<span>${type === 'success' ? icon('check') : '◌'}</span>${escapeHtml(message)}`; document.body.appendChild(toast);
  setTimeout(() => toast.remove(), 3500);
}

function readableError(error, fallback) {
  return String(error?.message || fallback).replace(/^Error invoking remote method '[^']+': Error:\s*/, '');
}

async function chooseImage() {
  if (!desktop || !getActiveCharacter()) return showToast('Choose a character first.', 'info');
  if (state.preview) return showToast('Start an empty gallery before adding your own portraits.', 'info');
  const character = getActiveCharacter();
  const target = activePortraitTarget();
  if (hasMaximumPortraits(character)) return showToast(`This character already has ${MAX_PORTRAIT_VARIANTS} portrait variants.`, 'info');
  try {
    const selected = await runPortraitSourceRequest(() => desktop.chooseImage(character.id)); if (!selected) return;
    const currentTarget = characterForPortraitTarget(target);
    if (!currentTarget) {
      if (selected.sourceId) releaseCropSource(selected);
      return showToast('The selected character is no longer available.', 'info');
    }
    if (selected.sourceId) return showCropModal({ ...selected, targetCharacterId: currentTarget.id, targetGalleryName: target.galleryName });
    await appendPortrait(currentTarget, selected, 'Portrait variant added.');
  } catch (error) { showToast(readableError(error, 'The portrait could not be added.'), 'info'); }
}

async function pasteClipboardPortrait() {
  if (state.cropSession || state.captureSession) return;
  if (!desktop) return showToast('Clipboard portraits are only available in the desktop app.', 'info');
  const target = activePortraitTarget();
  try {
    const source = await runPortraitSourceRequest(() => desktop.readClipboardImage());
    if (source === undefined) return;
    if (!source) return showToast('The clipboard does not contain an image.', 'info');
    openClipboardSource(source, target);
  } catch (error) {
    showToast(readableError(error, 'The clipboard image could not be read.'), 'info');
  }
}

async function pasteClipboardContent() {
  if (state.cropSession || state.captureSession || !desktop) return;
  const target = activePortraitTarget();
  try {
    const source = await runPortraitSourceRequest(() => desktop.readClipboardImage());
    if (source === undefined) return;
    if (source) return openClipboardSource(source, target);
    const clipboardText = await desktop.readClipboardText();
    if (isValidCk3Dna(clipboardText)) openClipboardDna(clipboardText);
  } catch (error) {
    showToast(readableError(error, 'The clipboard could not be read.'), 'info');
  }
}

function bindModalDelegation() {
  document.addEventListener('click', (event) => {
    const actionName = event.target.closest('[data-action]')?.dataset.action;
    if (state.modal && actionName) runModalAction(actionName);
    if (state.activeMenu && !event.target.closest('.window-chrome')) { state.activeMenu = null; render('chrome'); }
    if (state.contextMenu && !event.target.closest('.context-menu')) { state.contextMenu = null; render('context'); }
    if (state.filterPanelOpen && !event.target.closest('.filter-control')) { state.filterPanelOpen = false; render(); }
    if (state.sortMenuOpen && !event.target.closest('.sort-control')) { state.sortMenuOpen = false; render(); }
  });
}

function runModalAction(actionName) {
  void handleModalAction(actionName)
    .catch((error) => showToast(readableError(error, 'The requested action could not be completed.'), 'info'));
}

function installKeyboardShortcuts() {
  document.addEventListener('keydown', (event) => {
    if (trapLiveLinkConsentFocus(event)) return;
    const command = event.ctrlKey || event.metaKey;
    const key = event.key.toLowerCase();
    const target = event.target;
    const inComparisonTray = target instanceof Element && Boolean(target.closest('.comparison-tray'));
    const editingText = target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement || target?.isContentEditable;
    const blockedByCapture = state.captureSession && ((command && ['n', 'f', 'd', 'e'].includes(key)) || event.key === 'F2' || (command && key === 'v' && !editingText));
    if (blockedByCapture) { event.preventDefault(); return; }

    if (command && key === 'z' && !event.shiftKey && document.querySelector('#dna-input')) {
      event.preventDefault();
      undoDnaChange();
      return;
    }
    if (command && (key === 'y' || (key === 'z' && event.shiftKey)) && document.querySelector('#dna-input')) {
      event.preventDefault();
      redoDnaChange();
      return;
    }

    if (command && key === 'v') {
      if (editingText) return;
      event.preventDefault();
      void pasteClipboardContent();
      return;
    }
    if (command && key === 'c' && !editingText && !state.modal) {
      if (!getActiveCharacter()?.dna) return;
      event.preventDefault();
      copyDna();
      return;
    }
    if (command && key === 'n') {
      event.preventDefault();
      showCharacterModal();
      return;
    }
    if (command && key === 'f') {
      event.preventDefault();
      action('focus-search');
      return;
    }
    if (command && key === 's') {
      event.preventDefault();
      saveLibraryWithToast();
      return;
    }
    if (command && key === 'd' && !editingText) {
      event.preventDefault();
      duplicateSelectedCharacter();
      return;
    }
    if (command && key === 'e') {
      event.preventDefault();
      exportCollection();
      return;
    }
    if (!state.modal && state.activeId && !editingText && !inComparisonTray && ['ArrowLeft', 'ArrowRight'].includes(event.key)) {
      event.preventDefault();
      navigateQuickLook(event.key === 'ArrowLeft' ? -1 : 1);
      return;
    }
    if (event.key === 'F2' && !editingText && !inComparisonTray) {
      event.preventDefault();
      showManageModal();
      return;
    }
    if (event.key === 'Delete' && !editingText && !state.modal && !inComparisonTray) {
      event.preventDefault();
      if (state.galleryBatchMode) showGalleryBatchDeleteConfirmation();
      else if (state.batchMode) showBatchDeleteConfirmation();
      else if (state.focusContext === 'collection') showDeleteGalleryConfirmation();
      else if (state.focusContext === 'variant' && state.selectedVariantIndex !== null) showDeleteVariantConfirmation();
      else showDeleteConfirmation();
      return;
    }
    if (event.key === 'Enter' && document.activeElement?.dataset.action === 'save-dna') {
      event.preventDefault();
      runModalAction('save-dna');
      return;
    }
    const confirmationAction = state.modal && [
      'confirm-delete-gallery',
      'confirm-delete-gallery-batch',
      'confirm-paste-dna',
      'confirm-delete-batch',
      'confirm-delete-variant',
      'confirm-delete',
    ].find((actionName) => document.querySelector(`[data-action="${actionName}"]`));
    if (event.key === 'Enter' && confirmationAction) {
      event.preventDefault();
      runModalAction(confirmationAction);
      return;
    }
    if (event.key === 'Escape') {
      if (state.modal) { event.preventDefault(); runModalAction('close-modal'); }
      else if (state.activeMenu) { state.activeMenu = null; render('chrome'); }
      else if (state.contextMenu) { state.contextMenu = null; render('context'); }
      else if (state.filterPanelOpen) { state.filterPanelOpen = false; render(); }
      else if (state.sortMenuOpen) { state.sortMenuOpen = false; render(); focusWithoutScroll(document.querySelector('[data-action="sort-menu"]')); }
      else if (state.batchMode) cancelBatchSelection();
      else if (state.galleryBatchMode) cancelGalleryBatchSelection();
      else if (inComparisonTray && state.comparisonExpanded) { event.preventDefault(); collapseComparison(); }
      else if (state.activeId) { event.preventDefault(); closeQuickLook(); }
    }
  });
}

function installClipboardPasteHandler() {
  document.addEventListener('paste', (event) => {
    if (state.cropSession || state.captureSession) return;
    const items = [...(event.clipboardData?.items || [])];
    const files = [...(event.clipboardData?.files || [])];
    const imageItem = items.find((item) => item.kind === 'file' && (item.type.startsWith('image/') || isSupportedImageFile(item.getAsFile()?.name || '')));
    const imageFile = imageItem?.getAsFile() || files.find((file) => file.type.startsWith('image/') || isSupportedImageFile(file.name));
    if (imageFile) {
      event.preventDefault();
      openClipboardFile(imageFile).catch(() => showToast('The clipboard image could not be decoded.', 'info'));
      return;
    }

    const uriItem = items.find((item) => item.type === 'text/uri-list');
    if (uriItem) {
      event.preventDefault();
      const target = activePortraitTarget();
      uriItem.getAsString((value) => {
        if (!desktop) return showToast('Clipboard portraits are only available in the desktop app.', 'info');
        void runPortraitSourceRequest(() => desktop.readImagePath(value))
          .then((source) => {
            if (source === undefined) return;
            if (source) openClipboardSource(source, target);
            else showToast('The copied file is not a supported image.', 'info');
          })
          .catch((error) => showToast(readableError(error, 'The copied image path could not be read.'), 'info'));
      });
    }
  });
}

async function openClipboardFile(file) {
  const target = activePortraitTarget();
  const source = await runPortraitSourceRequest(async () => {
    const animated = file.type.toLowerCase() === 'image/gif' || /\.gif$/i.test(file.name);
    if (Number(file.size) > MAX_ANIMATED_PORTRAIT_BYTES) throw new Error('Portrait exceeds the 50 MB file-size limit.');
    const dataUrl = await new Promise((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(reader.result);
      reader.onerror = () => reject(reader.error);
      reader.readAsDataURL(file);
    });
    if (animated) {
      if (!desktop) throw new Error('Animated clipboard portraits are only available in the desktop app.');
      return desktop.prepareImageData(dataUrl);
    }
    const bitmap = await createImageBitmap(file);
    const dimensions = { width: bitmap.width, height: bitmap.height };
    bitmap.close();
    return { dataUrl, ...dimensions };
  });
  if (source) openClipboardSource(source, target);
}

function openClipboardSource(source, target = activePortraitTarget()) {
  const character = characterForPortraitTarget(target);
  if (target && !character) {
    releaseCropSource(source);
    return showToast('The selected character is no longer available.', 'info');
  }
  if (!character) return showCharacterModal(source);
  if (state.preview) { releaseCropSource(source); return showToast('Start an empty gallery before adding your own portraits.', 'info'); }
  if (hasMaximumPortraits(character)) { releaseCropSource(source); return showToast(`This character already has ${MAX_PORTRAIT_VARIANTS} portrait variants.`, 'info'); }
  showCropModal({ ...source, targetCharacterId: character.id, targetGalleryName: target.galleryName });
}

async function boot() {
  installEventDelegation();
  bindModalDelegation();
  installKeyboardShortcuts();
  installClipboardPasteHandler();
  desktop?.onPasteImage(() => { void pasteClipboardPortrait(); });
  desktop?.onCaptureToggle((sessionId) => toggleLiveCapture(sessionId));
  installGameDockBridge();
  await openLibrary();
}

let openingLibrary = false;

/* Runs at startup and behind Try again. Only a gallery that has read and drawn its archive
   becomes ready, and only a ready one may save: any other would replace the user's archive
   with what little it shows. */
async function openLibrary() {
  if (openingLibrary || state.libraryReady) return;
  openingLibrary = true;
  try {
    const loaded = desktop ? await desktop.load() : null;
    if (loaded) {
      state.galleries = loaded.galleries.map((gallery) => ({ ...gallery, characters: gallery.characters.map(normalizedCharacter) }));
      state.preview = false;
      state.previewArchive = null;
      state.dataDirectory = loaded.dataDirectory;
      state.activeGallery = state.galleries[0]?.name || 'Default';
      state.sort = gallerySortMode();
      if (!state.galleries.some((gallery) => gallery.characters.length)) {
        state.preview = true;
        state.previewArchive = state.galleries;
        state.galleries = [{ name: window.demoLibrary.name, characters: window.demoLibrary.characters.map((character) => ({ ...character, images: [] })) }];
        state.activeGallery = window.demoLibrary.name;
        state.sort = 'recent';
      }
    } else {
      state.preview = true;
      state.previewArchive = [{ name: 'Default', characters: [] }];
      state.galleries = [{ name: window.demoLibrary.name, characters: window.demoLibrary.characters.map((character) => ({ ...character, images: [] })) }];
      state.activeGallery = window.demoLibrary.name;
    }
    state.libraryError = '';
    state.startupWarning = loaded?.warning || '';
    syncGameDockLibrary();
    if (desktop?.getGameDockPreferences) {
      try { state.gameDockPreferences = await desktop.getGameDockPreferences(); } catch { /* Keep the safe, disabled default. */ }
    }
    render();
  } catch (error) {
    console.error('The archive could not be opened:', error);
    state.libraryError = readableError(error, 'The archive could not be read.');
    state.startupWarning = '';
    state.preview = true;
    state.previewArchive = [{ name: 'Default', characters: [] }];
    state.galleries = [{ name: 'Default', characters: [] }];
    state.activeGallery = 'Default';
    render();
    showToast('Your archive could not be opened.', 'info');
    return;
  } finally {
    openingLibrary = false;
  }
  state.libraryReady = true;
  receiveGameDockPreferences(state.gameDockPreferences);
  if (state.startupWarning) requestAnimationFrame(() => showToast(state.startupWarning, 'info'));
}

void boot().catch((error) => {
  console.error('Failed to initialize the renderer:', error);
  showToast(readableError(error, 'The application could not be initialized.'), 'info');
});
