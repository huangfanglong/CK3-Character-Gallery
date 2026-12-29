# Changelog

All notable changes to CK3 Character Gallery will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/)
and this project adheres to [Semantic Versioning](https://semver.org/).

## [5.0.0] - 2026-12-23

### Changed
- The app is now a native Windows program, written in Rust with [Rune](https://github.com/anomalyco/rune) instead of Electron. It looks and works as before and uses the same archive and settings.
- The app no longer unpacks itself every time it starts.
- New live portraits are saved as MP4 instead of WebM. Your existing ones still play. Version 4 and older cannot show the new ones, also not in an exported collection.
- Large collections show all of their characters right away instead of 48 at a time.
- When a recording reaches the 25-second limit, the best match found so far is used for a smooth loop.
- New visual effects: **Quick add**, **Import** and **Apply** in the game dock are now glass pills with moving colors. They hold still when animations are turned off in Windows.
- A click on one of these buttons is now easy to see: a drop of color spreads in it, it stays lit while it works, and the dock lights up when it is done.

### Added
- The licenses of the app and of the libraries and fonts in it, under **Help -> Licenses**.
- The menus in the title bar and those of a right click can be used with the arrow keys.

### Fixed
- Live Game Link now finds mods whose folder is given relative to CK3's folder in Documents.
- A change that could not be saved no longer takes later changes or portraits with it.
- An editor you are typing in no longer closes when an import or a duplicate is finished.
- Your last change is no longer lost when Windows shuts down right after it.
- Portraits taken from CK3 no longer contain a black picture when Windows delivers one for a moment.
- Import, Apply and Undo no longer wait for a long search of CK3, or fail because of it.
- A game dock that you turned off no longer appears when its settings are in use at launch.
- Animated portraits no longer keep playing while a borderless CK3 covers the gallery.
- Live Game Link no longer reads all of CK3's memory in the main menu or while a save loads. That could fill the RAM and keep Import and Apply off for minutes after loading.
- Clicking back into CK3 after typing in the game dock no longer closes the portrait frame or stops a recording.
- The recovery copy of a damaged archive is no longer deleted when saving fails, and the damaged archive stays in place until its replacement is ready.
- `Ctrl+N` no longer throws away what you typed in an open editor.
- A name you are still typing is no longer lost when you close the app.
- The README names the folder of your archive correctly.

### Removed
- Removed running the source code on macOS and Linux for now.

## [4.0.1] - 2026-12-22

### Added
- The app now runs only once at a time. Starting it again shows the window that is already open.
- A clear message with a "Try again" button when the archive cannot be opened, for example because another program is using it.
- Cards can be dropped in the empty space below the last row to move them to the end of a collection.
- New versions are now built from the source code by GitHub Actions and published on the [Releases page](https://github.com/huangfanglong/CK3-Character-Gallery/releases).

### Fixed

#### Archive and Collections
- One damaged record no longer hides the whole archive. The app opens everything else, says what it could not load, and keeps a copy of the original file.
- Recovery copies of damaged archives no longer keep characters or collection names that are later removed from the archive.
- An archive that could not be opened is no longer overwritten.
- The app no longer closes without a message when its archive is in use at launch.
- Dragging a card no longer scrambles the order of collections with more than 48 characters.
- Reordering collections during a search is now saved.
- Moving collections no longer deletes one of two with the same name.
- The first character is no longer lost in an archive without collections.
- Empty portrait entries no longer show the wrong cover or delete the wrong portrait.
- Double-clicking Import no longer imports a collection twice.
- Odd values in an exported collection no longer stop its import.
- An import that could not be saved no longer leaves portrait files behind.

#### CK3 Game Dock and Live Game Link
- Portraits captured while CK3 runs in a window are no longer offset.
- Renaming a collection no longer changes where the dock saves.
- Dock settings are no longer replaced by the defaults when their file is in use at launch.
- Closing a draft no longer removes Undo for applied DNA.
- Turning Live Game Link off no longer discards an open draft.
- Selecting another character no longer stops a running Live Game Link scan.
- Live Game Link no longer repeats a failed search or setup every second.
- The dock no longer reports a failure while Import or Apply is still running.
- "Try again" in the dock now uses the new CK3 window after the game was restarted.
- Closing the gallery during a capture no longer causes an error.
- Live Game Link now says correctly how often it reads CK3: about once a second while it is on and CK3 is in front.

#### Development
- The window tests no longer fail on slow computers.

## [4.0.0] - 2026-11-21

### Added
- Refreshed visual design with an overall more refined UI, Manrope variable typography, larger text, optical navigation and dialogs, animated collection transitions, and an in-game dock/dynamic island to make adding characters easier.
- Interactive comparison tray for comparing multiple characters' portraits and DNA, with per-record variant selection, tabs, and zoom.
- Optional living contact sheet feature toggle that only plays animated portraits on hover/focus.
- Seamless inline renaming for collections and character names.
- Automatic render/lazy load as you scroll: large collections render 48 cards at a time and load more on demand.
- CK3 Game Dock (Windows): an overlay strip on the foreground CK3 window. Hover to unfold the controls, quick-add a character from copied DNA, frame and save a 450 x 450 snapshot or live WebM portrait, and undo within 12 seconds. Preferences are stored locally in `ui-settings.json` and are not included in collection exports. `Ctrl+Alt+G` starts, stops, or finishes a dock recording.
- Live Game Link (Windows, opt-in): import persistent DNA from the character currently open in CK3, or apply a persistent/Base64 DNA blob, a selected gallery record's DNA to a selected character in-game.
- Animated distortion effect to the Quick Look panel when copying DNA from a selected portrait

### Fixed
- Character title glow is no longer clipped by hidden overflow text rectangle box.

## [3.1.0] - 2026-07-31

### Added
- Name colors, title glow customization, title color picker to character cards.
- Animated GIF support.
- Animated WebM support.
- Live portrait feature that record a user-defined frame in CK3 as animated WebM to use as an animated portrait. Uses a smart 'smooth loop' feature that keep passively recording after the recording ends within a user-defined time window, scores candidate frames across that recording window, selects the best one at the end, and remuxes the WebM to that boundary so that the looping animation of the character portrait can appear as smooth as possible without sudden jerks/resets back to first frame.

## [3.0.2] - 2026-07-22

### Fixed
- Fix app icon bug introduced in 3.0.1. See #10 and #12.

## [3.0.1] - 2026-07-18

### Added
- Add app icon for the packaged build.
- Adds the ability to move/batch move character cards between Collections/Galleries.
- Adds the ability to batch select Collections/Galleries and the ability to batch remove them
- Adds the ability to shortcut delete the selected Collection by clicking DEL on keyboard.
- Clicking outside of the COLLECTIONS left pane while in Collections batch selection mode will now cancel out batch selection mode.
- Add a batch selection mode indicator when in Collections batch select mode by displaying the numbers of currently selected Collections next to 'COLLECTIONS' on the left pane

### Fixed
- Fixes the "Open DNA Workbench" button disappearing when there are 15+ collections. See #6 and #8.

## [3.0.0] - 2026-07-15

Version 3 is a rewrite. Built with Electron 43. It keeps the local gallery idea and the existing development data, but updated to be more aesthetically pleasing and with more intuitive controls and tools.

These notes cover changes since the `v.2.0.1` tag.

### Added

#### Application Shell
- Electron main process with context-isolated preload bridge, replacing the Tkinter interface.
- Custom title bar and File, Edit, View, and Help menus.
- Card and compact-list views.
- Right click menus for collections, character cards, and table rows.
- In Compact list view, hovering over portrait entries will display a large preview of the portrait.
- Morph-preserved modal roots so live editor state survives unrelated re-renders.
- Scoped selection, modal, chrome, and context-menu rendering.
- Empty default state and a non-persistent sample collection for an empty archive.

#### Browsing the Archive
- Search across character names, titles, and tags.
- Combined toolbar panel; DNA status, Favorites only, and multiple tags can be combined with AND logic.
- Recent, oldest, alphabetical, and per-collection Custom sorting with drag-and-drop.
- Favorites stored in the local Electron profile with filled yellow stars (won't persist in Exported galleries/collections).
- Choosing a blank space will deselect whatever you have selected in the app, for intuitivity.

#### Character Records
- New dialogs for creating characters and collections.
- Sidebar and right-click controls to rename, duplicate, and delete collections.
- Drag-and-drop collection ordering in the sidebar.
- Notes can also act as a tag editor, `#`-prefixed words become tags and are highlighted, and searchable.
- Character card customizations with name color and title glow.
- DNA workbench with Clear DNA, Homogenize DNA, and local Ctrl+Z undo / Ctrl+Y redo history.
- Automatic local saves after record changes, with Ctrl+S for an explicit save.

#### Portraits and Variants
- Ctrl+V opens the new-character prompt when an image is in copy clipboard but no character is selected, the image continues into the crop window after naming. If a character is selected and CK3 DNA strings is copied, then paste the DNA into the selected character card instead, continuing into the DNA workbench with the DNA for confirmation.
- Ctrl+C when selecting a character card with DNA data copies its DNA; right-click Copy DNA and Paste DNA with confirmation before overwriting existing DNA.
- Standardized cropped clipboard portraits at 450x450 PNG.
- Portrait variant selection in the right pane with per-thumbnail image and large preview switching on selection.
- Delete acts on the selected portrait, with a separate confirmation dialog.

#### Data and Desktop Integration
- Export now uses a Save-style dialog with the collection folder name prefilled; no longer requires selecting a folder to save into.
- JSON saves written to a temporary file before replacing `galleries.json`.
- Timestamped recovery copies and persistent warnings when `galleries.json` is corrupt.
- Visible save-failure reporting and strict portrait copy errors for crop, export, import, and duplication.
- Portable folder export with `characters.json`, `gallery.json`, and copied per-character portraits.
- Import compatibility with v2 folders containing `characters.json` and images but no `gallery.json`.

### Fixed

- Duplicate character duplication now copies portrait files to independent paths, preventing data loss when the original is deleted.
- Corrupt galleries.json is renamed with a timestamp before recovery, preventing accidental overwrite.
- Archive-load failures and corruption now surface as persistent UI warnings and toasts instead of being silently swallowed.
- Character, batch, collection, and variant deletion save metadata first and remove only unreferenced portrait files.
- Export, import, and duplication now fail loudly when portrait copies fail instead of silently dropping files.
