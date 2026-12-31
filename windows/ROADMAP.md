<!-- pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE -->
# pry for Windows: roadmap

What's built, what's next, and the decisions already made for later versions, so they don't get lost. The macOS build follows the same list (see the spec section in [`macos/README.md`](../macos/README.md)). Shared specs live in [`docs/`](../docs).

## Built

| Version | What | Spec |
| --- | --- | --- |
| v0.1 | media playback (libmpv), audio waveform, text and hex views, Open with (HKCU) | `README.md` |
| — | quick actions in the bar: loop and speed, zoom, bytes per row | [docs/quick-actions.md](../docs/quick-actions.md) |
| v0.2 | HTML viewer: html, htm, xhtml, svg, mht, mhtml. Scripts off, no network | [docs/html-viewer.md](../docs/html-viewer.md) |
| v0.3 | converter: audio and video to mp4, webm, mp3, m4a, opus, flac, wav | [docs/converter.md](../docs/converter.md) |
| — | resident mode: about 20 ms warm from launch to first frame | [docs/resident.md](../docs/resident.md) |
| v0.4 (1/3) | image viewer; png/jpg/webp conversion | [docs/image-viewer.md](../docs/image-viewer.md) |
| v0.4 (2/3) | archives: list, preview, extract (zip, 7z, tar.*, rar, cab, iso) | [docs/archives.md](../docs/archives.md) |
| v0.4 (3/3) | compressing: zip, 7z (AES-256), tar.*; Compress with pry (HKCU) | [docs/archives.md](../docs/archives.md#compressing) |
| v0.5 | documents: pdf (Windows renderer), office, rtf, epub as safe HTML | [docs/documents.md](../docs/documents.md) |
| v0.6 (1/3) | animation: gif/apng/webp playback, Lottie | [docs/animation.md](../docs/animation.md) |
| v0.6 (2/3) | 2D art: psd, ora, kra, sketch, procreate, clip, aseprite, svgz, sgi, dpx, cineon | [docs/art.md](../docs/art.md) |
| v0.6 (3/3) | 3D: gltf/glb, obj, stl, ply, off, 3mf | [docs/model-viewer.md](../docs/model-viewer.md) |
| v0.7 | code editor: ropey, tree-sitter shading and errors, find/replace, atomic save | [docs/editor.md](../docs/editor.md) |

## Resident mode (built, as asked)

Opening a file costs about 200–300 ms cold (most of it creating the OpenGL context, see the README's speed notes). Resident mode removes that for every launch after the first:

- **Single instance.** The first launch stays alive in the tray after its window closes, with libmpv and the GPU context already set up.
- **Hand-off.** Later launches find it through a named mutex and a named pipe, pass the file path and exit at once. The resident instance shows a window and opens the file.
- **Target:** under 50 ms from an Explorer double-click to the first frame, measured with `--bench`. Report cold and warm numbers.
- **Tray menu** with "quit pry", and a setting to turn resident mode off.
- **libmpv delay-loaded**, so non-media files never touch it.
- **One window** reused when stepping through files in a folder.
- **Autostart at login**: optional, off by default.

## v0.4: images, archives and compressing

Viewers (already planned in the README's format table): images (png, jpeg, gif, webp, avif, heic, psd, raw…) and archives (zip, 7z, rar, tar and the compressed tars, iso, cbz…).

**Compressing**, decided:

- Writes **zip**, **7z** (optional **AES-256** encryption), **tar**, **tar.gz**, **tar.xz**, **tar.zst** and **tar.bz2**.
- **"Compress with pry"** in Explorer's context menu, registered under **HKCU only**, like Open with. No default app changes.
- **rar stays extract-only. pry never writes rar.**
- Extraction goes through `safepath::safe_join` (already in the code and tested), so no entry can land outside the target folder.

## v0.5: documents

pdf, doc, docx, xls, xlsx, ppt, pptx, odt, ods, odp, rtf, epub (from the README's format table).

## v0.6: 3D and animation

blend, fbx, gltf, glb, obj, stl, usd and friends, plus Lottie and animated webp (from the README's format table).

## v0.7: code editor

A small editor for text and code, decided:

- **Coloring with tree-sitter.**
- **Syntax errors only** (from tree-sitter's own error nodes). **No** LSP, linting, extensions, autocomplete, file tree or tabs.
- **Find and replace**, **go to line**, **undo**.
- **Atomic save**: write a temp file next to the original, then replace it, so a crash never leaves a half-written file.
- **Read-only by default.** **Ctrl+Shift+E** switches to editing. **Ctrl+E stays convert.**
- **ropey** for the text buffer.
- **Files over 50 MB open read-only, with no coloring.**
