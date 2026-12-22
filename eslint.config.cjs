const js = require('@eslint/js');
const globals = require('globals');
const promise = require('eslint-plugin-promise');

const rendererGlobals = Object.fromEntries([
  'MAX_PORTRAIT_VARIANTS', 'MAX_COLLECTION_NAME_LENGTH', 'readStoredFavorites', 'state', 'resetSelection', 'localPreviewGalleries', 'leavePreviewLibrary', 'restorePreviewLibrary', 'hasMaximumPortraits', 'modalPreserveAttribute', 'syncPortraitPlayback', 'setPortraitPlaybackActive', 'suppressPortraitFocusPlayback', 'allowPortraitFocusPlayback',
  'DEFAULT_CHARACTER_NAME_COLOR', 'DEFAULT_CHARACTER_TITLE_COLOR', 'DEFAULT_TITLE_GLOW_COLOR', 'CHARACTER_COLOR_PRESETS', 'normalizeAppearanceColor', 'applyCharacterAppearance', 'syncCharacterAppearance', 'showCharacterAppearanceModal', 'trapAppearanceFocus', 'updateAppearanceSelection', 'updateAppearancePreview', 'resetAppearanceEditor', 'saveCharacterAppearance',
  'morphAppContent', 'morphAppRegion', 'prefersReducedMotion', 'capturePortraitMotion', 'animateQuickLookOpen', 'animateQuickLookClose', 'animateQuickLookNavigation', 'captureCommandDockMotion', 'animateCommandDockMotion', 'captureLibraryMotion', 'animateLibraryTransition', 'syncCollectionIndicator', 'captureReorderMotion', 'animateReorderSiblings', 'animateReorderSettle',
  'chromeMarkup', 'contextMenuMarkup', 'cardMarkup', 'tableMarkup', 'sidebarMarkup', 'inspectorMarkup', 'mainMarkup', 'sortControlMarkup', 'filterPanelMarkup', 'emptyResultsMarkup',
  'comparisonRecords', 'comparisonTrayMarkup', 'renderComparison', 'toggleComparison', 'removeComparison', 'clearComparison', 'collapseComparison', 'setComparisonTab', 'setComparisonVariant', 'changeComparisonZoom',
  'showCropModal', 'initializeCropInteraction', 'resetCropPosition', 'clampCropOffset', 'applyCropTransform', 'saveCroppedPortrait', 'releaseCropSource', 'appendPortrait',
  'showLiveCaptureModal', 'refreshLiveCaptureSources', 'renderLiveCaptureModal', 'trapLiveCaptureFocus', 'selectLiveCaptureSource', 'setLiveCaptureShortcut', 'setLiveCaptureLoopSearchSeconds', 'initializeLiveCapturePreview', 'resetLiveCaptureCrop', 'centerLiveCaptureCrop', 'setLiveCaptureDrawMode', 'updateLiveCaptureCoordinate', 'drawLiveCaptureFrame', 'drawDockCursorlessSnapshot', 'toggleLiveCapture', 'finishLiveCapture', 'releaseLiveCapture', 'cancelLiveCapture',
  'captureAreaInVideo', 'captureCropFromArea', 'captureCropInArea', 'centeredCaptureCrop', 'clampCaptureCrop', 'defaultCaptureCrop', 'displayRectForVideo', 'dragCaptureCrop', 'moveCaptureCrop', 'normalizedCaptureCrop', 'resizeCaptureCrop', 'resizeCaptureCropFromCenter', 'restoredCaptureCrop', 'selectionRectForCrop', 'snapCaptureCrop', 'LIVE_CAPTURE_FPS', 'LIVE_CAPTURE_MAX_DURATION_MS', 'LIVE_CAPTURE_MAX_FRAMES', 'LIVE_CAPTURE_VIDEO_BITRATE', 'LIVE_CAPTURE_LOOP_SEARCH_SECONDS_DEFAULT', 'LIVE_CAPTURE_LOOP_SEARCH_SECONDS_MAX', 'LIVE_CAPTURE_LOOP_OVERLAP_FRAMES', 'LIVE_CAPTURE_LOOP_MATCH_BEFORE_FRAMES', 'LIVE_CAPTURE_LOOP_MATCH_AFTER_FRAMES', 'LIVE_CAPTURE_LOOP_MIN_BODY_FRAMES', 'LIVE_CAPTURE_LOOP_DESCRIPTOR_SIZE', 'LIVE_CAPTURE_LOOP_ANCHOR_MAX_DISTANCE', 'LIVE_CAPTURE_LOOP_WINDOW_MAX_DISTANCE', 'LIVE_CAPTURE_LOOP_MOTION_MAX_DISTANCE', 'LIVE_CAPTURE_LOOP_SCORE_MAX', 'normalizeLiveCaptureLoopSearchSeconds', 'createLiveCaptureLoopProcessor', 'createLiveCaptureEncoder',
  'showCharacterModal', 'showGalleryModal', 'showRenameGalleryModal', 'showDeleteGalleryConfirmation', 'showGalleryBatchDeleteConfirmation', 'showImportModal', 'showNoteModal', 'syncNoteHighlightScroll', 'updateNoteHighlights', 'showManageModal', 'showTransferCharacterModal', 'showDeleteConfirmation', 'showDeleteVariantConfirmation', 'showBatchDeleteConfirmation', 'showDnaOverwriteConfirmation', 'handleModalAction', 'deleteSelectedVariant', 'showLiveGameLinkConsent', 'receiveGameDockPreferences', 'trapLiveLinkConsentFocus',
  'duplicateSelectedCharacter', 'transferCharacters', 'uniqueCollectionName', 'duplicateActiveGallery', 'copyDna', 'saveLibrary', 'referencedImagePaths', 'cleanupUnusedPortraits', 'exportCollection', 'importCollection',
  'showDnaModal', 'isValidCk3Dna', 'openClipboardDna', 'pasteDnaFromClipboard', 'homogenizeDna', 'updateDnaCount', 'recordDnaHistory', 'setDnaEditorValue', 'undoDnaChange', 'redoDnaChange', 'playQuickLookWave',
  'desktop', 'app', 'SORT_OPTIONS', 'escapeHtml', 'noteTags', 'highlightedNoteMarkup', 'characterTags', 'activeFilterCount', 'availableTags', 'clearFilters', 'getGallery', 'getCharacters', 'getViewCharacters', 'getActiveCharacter', 'gallerySortMode', 'normalizedCharacter', 'visibleCharacters', 'imageUrlFor', 'coverVariantIndex', 'portraitMarkup', 'icon', 'render', 'renderChrome', 'focusWithoutScroll', 'updateImageUrls', 'runPortraitSourceRequest', 'activePortraitTarget', 'characterForPortraitTarget', 'MAX_ANIMATED_PORTRAIT_BYTES', 'installEventDelegation', 'openContextMenu', 'handleContextAction', 'saveCollectionOrder', 'setSortMode', 'saveCustomCardOrder', 'cycleCardPortrait', 'toggleFavorite', 'saveCharacterTitle', 'startBatchSelection', 'cancelBatchSelection', 'toggleBatchSelection', 'selectAllVisibleCharacters', 'startGalleryBatchSelection', 'cancelGalleryBatchSelection', 'toggleGalleryBatchSelection', 'restoreSelectionFocus', 'action', 'showToast', 'readableError', 'chooseImage', 'pasteClipboardPortrait', 'pasteClipboardContent', 'bindModalDelegation', 'runModalAction', 'installKeyboardShortcuts', 'installClipboardPasteHandler', 'openClipboardFile', 'openClipboardSource', 'boot',
  'createCharacterRecord', 'removeCreatedCharacter', 'bindCharacterGallery', 'dockWorkflow', 'dockBusyError', 'publishDockState', 'installGameDockBridge', 'setGameDockEnabled', 'showGameDockHelp', 'syncGameDockLibrary', 'syncLiveGameSelection', 'setLiveGameLinkChoice', 'setLiveGameLinkEnabled', 'startDockLiveCapture', 'dockCaptureFraming', 'releaseDockCapture', 'updateDockCaptureCrop', 'resetDockCaptureCrop',
].map((name) => [name, name === 'dockWorkflow' ? 'writable' : 'readonly']));

module.exports = [
  {
    ignores: ['character_gallery_data/**', 'node_modules/**', 'release/**', 'reference/**', 'tools/**', 'redesign/**', '.agents/**', '.impeccable/**', 'renderer/vendor/**'],
  },
  js.configs.recommended,
  {
    files: ['**/*.{js,cjs}'],
    plugins: { promise },
    rules: {
      'no-empty': ['error', { allowEmptyCatch: true }],
      'no-unused-vars': ['error', { argsIgnorePattern: '^_' }],
      'promise/catch-or-return': 'error',
      'promise/no-return-wrap': 'error',
      'promise/param-names': 'error',
    },
  },
  {
    files: ['electron/**/*.cjs', 'scripts/**/*.cjs', 'eslint.config.cjs'],
    languageOptions: {
      globals: globals.node,
      sourceType: 'commonjs',
    },
  },
  {
    files: ['renderer/**/*.js'],
    languageOptions: {
      globals: { ...globals.browser, ...rendererGlobals },
      sourceType: 'script',
    },
    rules: {
      // Renderer files are ordered classic scripts, so declarations are consumed across files.
      'no-redeclare': ['error', { builtinGlobals: false }],
      'no-unused-vars': 'off',
    },
  },
  {
    files: ['electron/capture-hud.js'],
    languageOptions: { globals: globals.browser },
  },
  {
    files: ['electron/game-dock.js'],
    languageOptions: {
      globals: {
        ...globals.browser,
        displayRectForVideo: 'readonly',
        dockSurfacePlacement: 'readonly',
        moveCaptureCrop: 'readonly',
        normalizedCaptureCrop: 'readonly',
        resizeCaptureCrop: 'readonly',
        resizeCaptureCropFromCenter: 'readonly',
        restoredCaptureCrop: 'readonly',
        selectionRectForCrop: 'readonly',
      },
    },
  },
  {
    files: ['renderer/capture-geometry.js', 'electron/game-dock-geometry.js'],
    languageOptions: { globals: { module: 'readonly' } },
  },
  {
    files: ['renderer/dna-validation.js'],
    languageOptions: { globals: { module: 'readonly', Buffer: 'readonly' } },
  },
  {
    files: ['electron/gallery-transfer.cjs'],
    rules: {
      // The folder-name sanitizer intentionally strips ASCII control characters.
      'no-control-regex': 'off',
    },
  },
];
