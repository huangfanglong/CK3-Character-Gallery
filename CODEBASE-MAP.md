# CK3 Character Gallery Codebase Map

A native Windows program in Rust. [Rune](https://github.com/anomalyco/rune) draws the windows. It is pinned to one commit in `Cargo.toml`, because it changes often.

Version: see `Cargo.toml`. The latest changes are in [CHANGELOG.md](CHANGELOG.md).

## Overview

```text
src/                 the program: one process, one UI thread
  gallery/           what the gallery knows and does     (state, no drawing)
  ui/                what the gallery looks like         (drawing, no decisions)
  dock/              the dock and the portrait frame over CK3
  live.rs            taking a portrait of the game, shared by gallery and dock
crates/archive       files: collections, characters, portraits, settings, import and export
crates/capture       CK3's window: finding, taking pictures, recording loops, the pointer guard
crates/live-link     CK3's memory: reading and writing the DNA of the open character
crates/licenses      a tool that collects the licenses of the program and all libraries
```

The three libraries know nothing about the user interface or about each other. They block, or answer on a thread of their own. `src/` brings their answers back to the UI thread.

## How a change travels

1. A view in `src/ui/` or `src/dock/view.rs` calls a method of `Gallery` (`src/gallery/`).
2. The method changes the state. The next frame shows it at once.
3. `Gallery::save` hands a copy of the archive to the one saver thread (`Saver` in `archive_io.rs`), which writes one save after the other.
4. If saving fails, the callback of `save` takes back its own change and nothing else. What the user entered about a character, such as names, notes, DNA and colors, stays, and the next save contains it.

Every save writes the whole archive. So a change has only failed if all later saves fail as well, and `Gallery::saved` waits for them before it takes anything back, the newest change first. Portrait files are deleted after that, because a character that comes back needs them.

Everything else that touches files or the game runs through `Gallery::in_background`. Its result arrives in a closure on the UI thread, which has to expect that the user went on meanwhile: characters can be gone, collections renamed and dialogs closed. While a dialog is open, such a result must not change what is selected.

After a failed start (`ArchiveState::Failed`) the gallery is empty while the file on disk is not. `Gallery::save` refuses to write until the archive is open. A settings file that another program holds is read again every second (`Gallery::poll_settings`), and nothing is saved over it before. The same goes for the old profile that the settings are taken over from. The dock stays away until its settings are known, because the user may have turned it off.

When Windows shuts down it ends the program right after the hook `on_quit` in `main.rs`, so that hook waits for the last save. Otherwise the window closes at once, and `on_quit_cleanup` waits behind the scenes.

## The program (`src/`)

| File | Content |
| --- | --- |
| `main.rs` | Start, where the archive is, closing with the last save |
| `instance.rs` | Only one gallery per archive. A second start shows the open window. Notices an open version 3 or 4 |
| `gallery/mod.rs` | `Gallery` with everything the program knows, dialogs, menus, messages |
| `gallery/archive_io.rs` | Background work, opening, saving, settings, import and export |
| `gallery/library.rs` | Search, filters, sorting, selection, Quick Look |
| `gallery/edits.rs` | Creating, renaming, moving, copying and deleting |
| `gallery/portraits.rs` | The cache of pictures and players, their pause behind the game, cropping, covers, variants |
| `gallery/clipboard.rs` | Pasting pictures and DNA, the DNA workbench |
| `gallery/reorder.rs` | Dragging cards and collections, also while a search hides some |
| `gallery/compare.rs`, `appearance.rs`, `keys.rs` | Comparison, colors, keyboard shortcuts |
| `live.rs` | Phases of a capture, the hotkey, snapshots and loops |
| `capture_window.rs`, `hud.rs` | The gallery's capture window and the display over the game |
| `dock/mod.rs` | The dock's state, preferences and commands |
| `dock/draft.rs` | A character from copied DNA to its portrait, Undo, Try again |
| `dock/link.rs` | Live Game Link: looking for the open character, Import, Apply, Undo |
| `dock/view.rs`, `frame.rs`, `window.rs` | The two windows over the game |
| `ui/` | One file for each part of the window. `theme.rs` and `widgets.rs` are shared |
| `windows.rs` | Calls to Windows for names, dates, folders, displays and window styles |

Element keys such as `card-<id>` identify elements for animations, focus and the tests.

## The archive (`crates/archive`)

```text
%APPDATA%\ck3-character-gallery\character_gallery_data\
  galleries.json             all collections and characters
  galleries.json.corrupt-*   a copy from before damaged entries were left out
  images\<character id>\     PNG, JPG, BMP, GIF, WebP, MP4 and WebM portraits
  gallery-settings.json      favorites, portrait frames, loop search
  ui-settings.json           the dock and Live Game Link
  live-layout-cache.json     what Live Game Link learned about a build of CK3
```

- The folder is the one of versions 3 and 4. Electron named it after the package, not after the product.
- The format is the one of version 4, so both can open an archive. Unknown fields are kept.
- `store.rs` replaces files through a temporary one. It leaves out only what is damaged, after copying the original. When the user deletes something, these copies go as well, but only once the new archive is in place.
- `old_profile.rs` reads favorites and settings once from the browser profile of version 4.

## Taking portraits (`crates/capture`)

- `grabber.rs` asks the game itself for its picture (`PrintWindow`), so neither the pointer nor windows in front of it are part of it. Windows sometimes delivers a blank one instead, which is taken again.
- `recorder.rs` takes 30 pictures a second, for at most 25 seconds. `loops.rs` compares them with the beginning until one fits. Without a match, the end fades into the beginning.
- `encoder.rs` uses the H.264 encoder of Windows, `mp4.rs` writes the file. The colors are BT.709.
- `monitor.rs` tells when CK3 comes to the front, moves or goes.
- `cursor.rs` keeps the pointer from scrolling the game's map while it is on the dock at the edge of the screen.

Version 3 and 4 recorded WebM. Windows reads the colors of those files by the wrong rules, which `src/ui/portrait.rs` corrects with a small shader. They also remembered the portrait frame in a picture of the whole window. Those frames are kept apart from new ones (`whole_window_frames`), and `frame_of_version_4` in `src/live.rs` converts them.

## Live Game Link (`crates/live-link`)

`LiveLink` runs one request after the other on its thread: `detect`, `import`, `apply`, `undo`.

1. `image.rs`, `layout.rs` and `x64.rs` find the fields of the running build through its type information and code. What was found is cached for each build.
2. `session.rs` finds the character whose window is open. One of CK3's variables always leads to an object that tells what CK3 is doing (`STATES` in `image.rs`). In the main menu and while a save loads there is nothing to find. In a running game, pointers lead from there to the window.
   Only if that fails for 30 seconds, as in a build that keeps its pointers elsewhere, the heap is searched, with longer and longer pauses. The search leaves out graphics memory and everything that is not in RAM. Reading all of it would take minutes and could need more RAM than the computer has.
3. `catalog.rs` and `genes.rs` read the genes of the game and its enabled mods, in the order the game uses.
4. `dna.rs` turns the four bytes per gene into text and back.

`apply` writes only if the character still has the DNA that was read before. It reads the result back, and restores the old DNA if that does not match. Anything unexpected ends the request without writing.

The dock allows one action at a time (`LinkWork` in `dock/link.rs`): a second Apply would take the DNA of the first one for the original. Turning the link off ends everything but a write that has begun, and the dock says how that ended.

- An action ends the search that looks for the open character all the time, so it does not wait for it.
- Every step before a write asks `Stop` (`process.rs`) whether the request has to end: the link was turned off, something newer goes first, or its 90 seconds are over. They begin when the thread begins with the request. A write never asks, so no time limit can cut it off.
- A thread that has an open request but has not asked for a minute is stuck in a call to Windows (`Pulse` in `process.rs`). `LiveLink::leave_stuck_thread` leaves it behind, or replaces it if it has ended. The next import or write waits until a write that was left behind is over (`changes` in `engine.rs`).

## The dock

- `Monitor` reports the game in front, `Gallery::game_changed` moves the windows over it. `Gallery::displays_changed` puts them into place again when a display comes, goes or changes.
- The windows are always on top and never take the keyboard, except while a text field of the dock is used (`take_keyboard`, `let_go_of_keyboard` in `dock/window.rs`).
- Only elements marked with `.hit()` receive the pointer. Everything else belongs to the game.
- The dock's window reaches above the edge of the screen (`LIFT` in `dock/window.rs`), because a pointer that is thrown against the edge aims beyond it.
- The view reports where it is drawn (`report_outline`). `update_guard` passes that on to the pointer guard.
- The dock looks at the clipboard every 400 ms, and only while its bar is visible. Quick add and Apply read it once more. The program that owns it can hang, so they stop waiting after ten seconds (`CLIPBOARD_LIMIT`) and ignore an answer that comes later.
- When a text field of the dock loses the keyboard, Windows says so before the monitor knows who has it now. `Gallery::settle_leaving` waits until that is clear. Only another window in front means that the user left the game.
- A command that waits for something is refused while another one runs (`Dock::is_busy`).

## Tests and releases

- `src/tests/` and `src/dock/tests.rs` drive the real interface without a window: clicks, keys, drags, the clipboard and file dialogs. `Test::break_saving` makes saves fail.
- The tests of `crates/capture` use windows on a desktop that is never shown. So does the one for portraits behind the game, with `capture::testing`.
- The tests of `crates/live-link` read a small simulated game (`simulation.rs`).
- `.github/workflows/ci.yml` runs all checks for every push. At the end it starts the finished program and closes it again. On `main` it publishes the program as a release if there is none for the version in `Cargo.toml` yet. The text of the release is that version's section of the changelog.

To release a version: change `version` in `Cargo.toml`, run `cargo build`, and add a section to the changelog.
