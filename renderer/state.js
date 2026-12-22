const MAX_PORTRAIT_VARIANTS = 5;
const MAX_COLLECTION_NAME_LENGTH = 120;

function readStoredFavorites() {
  try {
    const stored = JSON.parse(localStorage.getItem('ck3-favorites') || '[]');
    return new Set(Array.isArray(stored) ? stored.filter((id) => typeof id === 'string') : []);
  } catch {
    return new Set();
  }
}

const state = {
  galleries: [],
  activeGallery: 'Default',
  galleryRenameSource: null,
  characterNameRenameSource: null,
  allGalleries: false,
  activeId: null,
  focusContext: 'character',
  selectedVariantIndex: null,
  comparisonIds: [],
  comparisonExpanded: false,
  comparisonTab: 'portraits',
  comparisonZoom: 1,
  comparisonVariants: new Map(),
  quickTab: 'overview',
  imageUrls: new Map(),
  query: '',
  galleryQuery: '',
  visibleLimit: 48,
  filters: { dna: 'all', favorites: false, tags: new Set() },
  filterPanelOpen: false,
  sortMenuOpen: false,
  sort: 'recent',
  view: 'cards',
  livingContact: localStorage.getItem('ck3-living-contact') === 'true',
  preview: false,
  previewArchive: null,
  dataDirectory: '',
  startupWarning: '',
  libraryError: '',
  modal: null,
  importFolder: null,
  activeMenu: null,
  cropSession: null,
  captureSession: null,
  gameDockPreferences: { enabled: true, position: 'center', collection: '', liveLink: { decision: 'undecided', enabled: false } },
  libraryReady: false,
  liveLinkConsentPending: false,
  pendingPortraitSource: null,
  pendingDnaSource: null,
  dnaHistory: null,
  focusDnaSave: false,
  transferCharacterIds: [],
  batchMode: false,
  selectedCharacterIds: new Set(),
  galleryBatchMode: false,
  selectedGalleryNames: new Set(),
  contextMenu: null,
  favorites: readStoredFavorites(),
};

function resetSelection(activeId = null) {
  state.activeId = activeId;
  state.focusContext = 'character';
  state.selectedVariantIndex = null;
  state.quickTab = 'overview';
}

function localPreviewGalleries() {
  return Array.isArray(state.previewArchive) && state.previewArchive.length
    ? state.previewArchive
    : [{ name: 'Default', characters: [] }];
}

function leavePreviewLibrary() {
  if (!state.preview) return null;
  const snapshot = {
    galleries: state.galleries,
    previewArchive: state.previewArchive,
    activeGallery: state.activeGallery,
    allGalleries: state.allGalleries,
    sort: state.sort,
    activeId: state.activeId,
    focusContext: state.focusContext,
    selectedVariantIndex: state.selectedVariantIndex,
    quickTab: state.quickTab,
  };
  state.galleries = localPreviewGalleries();
  state.previewArchive = null;
  state.preview = false;
  state.activeGallery = state.galleries[0].name;
  state.allGalleries = false;
  state.sort = 'recent';
  resetSelection();
  return snapshot;
}

function restorePreviewLibrary(snapshot) {
  if (!snapshot) return;
  state.preview = true;
  state.galleries = snapshot.galleries;
  state.previewArchive = snapshot.previewArchive;
  state.activeGallery = snapshot.activeGallery;
  state.allGalleries = snapshot.allGalleries;
  state.sort = snapshot.sort;
  state.activeId = snapshot.activeId;
  state.focusContext = snapshot.focusContext;
  state.selectedVariantIndex = snapshot.selectedVariantIndex;
  state.quickTab = snapshot.quickTab;
}

function hasMaximumPortraits(character) {
  return (character?.images?.length || 0) >= MAX_PORTRAIT_VARIANTS;
}

/* Modals that manage their own DOM (crop stage, note highlighter, DNA editor) tag their root
   with a unique data-preserve token so morphing leaves the live subtree alone; a fresh token
   per modal instance still lets a replacement modal render normally. */
let modalPreserveCounter = 0;

function modalPreserveAttribute(name) {
  modalPreserveCounter += 1;
  return `data-preserve="${name}-${modalPreserveCounter}"`;
}
