<!-- pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE -->
# Quick actions

The top bar holds `convert` and, behind a thin divider, a few controls that change with what's open. Both builds follow this page. On Windows they sit after `convert`; on macOS `convert` is at the right edge (the window controls own the left), so they sit just left of it.

## Rules

- **Few and plain.** At most two controls per view. Text only, in the bar's own font, grey at rest and white on hover. No icons, no colour, no boxes.
- **Instant.** A change applies on the click or key press, with no apply button and no restart.
- **No startup cost.** Nothing is read from disk at launch. At the defaults pry sends nothing to the player, so first audio and the first window frame are untouched.
- **Per window, for the session.** Settings carry over when you open the next file in the same window (handy for a folder of lectures at 1.5x) and reset when pry closes. Nothing is saved to disk.
- **Follow the view, not the extension.** A text file switched to hex (Ctrl+H) shows the hex actions.
- **Hidden when they don't apply.** Nothing open, or still detecting: the bar shows only `convert`.

## Per view

| View | Opens | Actions |
| --- | --- | --- |
| Media | audio and video (mpv) | loop, speed |
| Text | text, code, subtitles | zoom |
| Hex | binary and unknown files, and anything in hex view | bytes per row, zoom |
| Page (v0.2) | html, htm, xhtml, svg, mht, mhtml | zoom, `source` |
| Page source | a page shown as text with `source` | zoom, `page` |
| Document (v0.5) | pdf, docx, xlsx, pptx, odt, rtf, epub… | zoom |
| Archive (v0.4) | zip, 7z, tar.*, rar, cab, iso… | `extract all`, password (only when encrypted) |
| Compress (v0.4) | Compress with pry on files and folders | format, password (7z only), `compress` |
| Image (v0.4) | png, jpeg, gif, webp, avif, heic, raw, tga, exr… | zoom (`fit` or steps), backdrop (checker / black / white) |

Images, archives and documents open in hex until their viewers ship (v0.4 and later). Each viewer adds its own row to this table when it lands, and stays within two actions.

### Source and page (pages)

- `source` shows the page's markup in the text view. `page` goes back to the rendered page.
- The zoom steps are the same as text. On a page they drive the web engine's zoom, so the layout reflows.

### Loop (media)

- Drawn as `□ loop` when off and `■ loop` when on (hollow and filled square, with the word, never colour alone).
- Sets mpv's `loop-file` to `inf` or `no`.
- Keys: Ctrl+L (Windows), ⌘L (macOS). Also in the right-click menu on Windows and the Playback menu on macOS, both with a check mark.

### Speed (media)

- Drawn as `speed − 1x +`. `−` and `+` step, clicking the value goes back to 1x. A step at either end is greyed out.
- Steps: 0.5, 0.75, 1, 1.25, 1.5, 1.75, 2. Labels drop trailing zeros: `0.75x`, `1.5x`, `2x`.
- Sets mpv's `speed` property. mpv keeps pitch by default (its `audio-pitch-correction` is on), so voices don't chipmunk.
- Keys: `[` slower, `]` faster, Backspace back to 1x. These are mpv's own defaults, so they match what mpv users expect. On macOS they're also in the Playback menu (⌘[ and ⌘] stay next and previous file).
- macOS plays through VLC: the same steps go to its `rate`, and VLC's audio time-stretch keeps the pitch too.

### Zoom (text and hex)

- Drawn as `zoom − 100% +`. Same stepper as speed: the value resets to 100%.
- Steps: 70, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300 %, as a factor on the viewer font (13 px on Windows, 12 pt on macOS). Row height and the line-number gutter scale with it.
- Only the file's rows zoom. The bar and banner stay the same size.
- Keys: Ctrl+= or Ctrl++ (numpad too) in, Ctrl+- out, Ctrl+0 back to 100% (⌘ on macOS, where they're in the View menu). These replace the UI framework's own whole-window zoom.
- Text and hex share one zoom.

### Bytes per row (hex)

- Drawn as `bytes 8 16 32`, with the current width white.
- The extra space between groups stays every 8 bytes at any width.
- Changing it keeps the byte at the top of the view in place, so you don't lose your spot.
- 32 needs a wide window (about 1000 px at 100%). The row is clipped, not wrapped, when the window is narrower.
- No key. It's a rare change.
