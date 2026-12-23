# CK3 Character Gallery

[![Electron CI](https://github.com/huangfanglong/CK3-Character-Gallery/actions/workflows/ci.yml/badge.svg)](https://github.com/huangfanglong/CK3-Character-Gallery/actions/workflows/ci.yml)

![The redesigned Bloodline archive, Quick Look, and portrait comparison](docs/media/live-portraits-demo.gif)

A local character archive for Crusader Kings III.

## Your archive

Each character can hold:

- Up to five portrait variants, including still images, animated GIFs, and WebM portraits
- Persistent DNA or a Base64 DNA string
- A title, tags, and reference notes
- Custom name, title, and glow colors

The bottom dock keeps the everyday controls together:

- Search, filters, and sorting
- Comfortable grid, compact grid, and compact list
- Favorites and multiple selection
- A toggle which enable portrait animations only when you hover or focus it

## Add characters while playing

### CK3 game dock

On Windows, Bloodline can place a thin strip at the top of a visible CK3 window, called a dock (dynamic island users should be familiar) to help make saving & importing characters in & out of the game easier & more convenient.

1. Keep Bloodline running and leave **View -> CK3 game dock** enabled.
2. Choose a destination collection in the dock.
3. Copy persistent or Base64 DNA in CK3, then choose **Quick add** (always recommend using Persistent DNA instead as it can survive major game version changes, even if imperfectly).
4. Give the character a name and choose **Save DNA only** or **Create & frame** to also take photos/record for live portrait (recommend doing this in Barbershop).

**Snapshot** saves a 450 × 450 PNG. **Live portrait** records a 450 × 450 WebM at 30 FPS for up to 25 seconds. Don't worry about the mouse cursor as it won't be captured in the photos or the live record.

Press `Ctrl+Alt+G` in CK3 to start or stop a live recording. Smooth Loop Search can spend an extra 1 to 25 seconds looking for a clean return to the first frame. Press the shortcut again during the search to finish right away. For best Smooth Loop result, use 10 seconds.

If CK3 runs as administrator, run Bloodline at the same level so Windows delivers input normally.

### Optional Live Game Link

Live Game Link adds **Import** and **Apply** to the dock. Your choice is requested once on first launch, you can change it later under **File -> Live Game Link**.

- **Import** reads persistent DNA from the character currently open in CK3 & prepares a new archive entry.
- **Apply** uses persistent or Base64 DNA from the clipboard. With no copied DNA, it can use persistent DNA from the character selected in Bloodline.
- **Undo** is available for 18 seconds after Apply. Each new Apply replaces the previous Undo & restarts the timer.

Persistent DNA is matched to genes by name. Unknown genes are skipped, & genes missing from an older record keep the selected character's current values. Base64 DNA is positional, so it should come from the same game version & mod setup.

While Live Game Link is on & CK3 is in front, it reads the CK3 process about once a second to see which character window is open. It writes to CK3 only when you use **Apply** or **Undo**. Quick add & portrait capture work without it. Game & mod updates can still cause unsupported layouts or DNA differences.

Open **View -> Game dock guide** for a quick reference inside the app.

## Everyday use

1. Create a character with `Ctrl+N` or **New character**.
2. Paste an image with `Ctrl+V` to create a character or add a portrait to the selected record.
3. Paste copied CK3 DNA with `Ctrl+V` to create a character or update the selected record.
4. Use `Ctrl+C` to copy DNA from the selected character.
5. Drag portraits to arrange a collection in custom order.
6. Use **Import collection** and **Export collection** to move archives between computers.

Favorites stay on the current computer. Collection exports include the records and portraits, but not favorites or dock preferences.

## Run

You need Node.js 22.12 or newer.

```bash
npm install
npm run dev
```

Build an unpacked Windows app:

```bash
npm run package:win:dir
```

Build the portable Windows executable:

```bash
npm ci --include=dev
npm test
npm run package:win
```

Build output goes to `release/`.

When a new version reaches `main`, GitHub Actions builds the same executable from source and publishes it on the [Releases page](https://github.com/huangfanglong/CK3-Character-Gallery/releases). `package.json`, `package-lock.json` and [CHANGELOG.md](CHANGELOG.md) must agree on the version. Its changelog section becomes the release notes.

## Shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+N` | New character |
| `Ctrl+F` | Search characters |
| `Ctrl+S` | Save archive |
| `Ctrl+D` | Duplicate selected character |
| `Ctrl+E` | Export current collection |
| `Ctrl+V` | Paste a portrait or DNA |
| `Ctrl+C` | Copy selected DNA |
| `Ctrl+Z` | Undo a DNA workbench edit |
| `Ctrl+Y` | Redo a DNA workbench edit |
| `Ctrl+Click` | Add a character to the current selection |
| `F2` | Manage selected record |
| `Delete` | Delete the focused portrait, character, or selection |
| `Escape` | Close the active panel or leave selection mode |
| `Ctrl+Alt+G` | Start, stop, or finish a live portrait capture |

Command shortcuts also accept Command on macOS, though the app has not been tested there.

## Local data

The Windows archive lives at:

```text
%APPDATA%\CK3 Character Gallery\character_gallery_data\
  galleries.json
  images\
    <character_id>\
      <portrait files>
```

The app runs only once at a time. Starting it again shows the window that is already open.

Writes to `galleries.json` use a temporary file followed by a rename. Older v2 collection exports can still be imported.

## Development checks

```bash
npm run lint
npm test
```

The renderer test uses an isolated temporary archive. Optional Windows runtime checks are listed in `package.json`. Some move the mouse inside test windows, so avoid using the pointer while they run.

See [CHANGELOG.md](CHANGELOG.md) for release history and [CODEBASE-MAP.md](CODEBASE-MAP.md) for a tour of the source.

## Contributing

Bug reports and pull requests are welcome. Please include a focused check for behavior changes when practical.

## License

MIT
