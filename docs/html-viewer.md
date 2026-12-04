<!-- pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE -->
# HTML viewer (v0.2)

pry shows web pages saved on disk the way a browser would, but treats them as documents: **shown, never run, never online.** Both builds follow this page. Windows has it from the `html-viewer` branch (WebView2). macOS should use WKWebView, with the same rules.

## What opens in it

| Extension | Notes |
| --- | --- |
| `html`, `htm`, `xhtml` | loaded from the file's own folder, so `page_files/` and relative CSS and images work |
| `svg` | drawn as an image (`<img>`) on a light checkerboard, centred and scaled down to fit |
| `mht`, `mhtml` | the page and its parts come out of the one file (see below) |

A file counts as a page when its extension is one of these and its content looks like text, or when it has no telling extension but starts with `<!doctype html`, `<html` or `<svg`, or is a `multipart/related` MIME file. Anything else stays text or hex.

## The rules

1. **No scripts.** JavaScript is switched off in the engine's settings (WebView2 `IsScriptEnabled = false`; WKWebView `allowsContentJavaScript = false`). Every response also carries the CSP below, so a script can't run even if a setting is missed. SVG goes through `<img>`, which never runs scripts.
2. **No network.** Pages load from pry's own origin (`http://pry.localhost/` on Windows, a `pry:` scheme handler on macOS), answered by pry from disk. The CSP only allows that origin and `data:`, so remote images, fonts, styles and tracking pixels never load. Nothing is fetched, ever.
3. **Only the file's folder.** pry answers requests for the page's folder and below. `..`, absolute paths, drive letters and device names are refused (`safepath::safe_join`, the same check archives will use).
4. **Links don't leave.** Clicking a link to another file in the same folder opens it. Any other link isn't followed. The bar shows `link not followed: <url>` for 4 seconds, and nothing opens in a browser. New windows and downloads are refused.
5. **Not remembered.** The engine runs in private mode (no cookies or storage kept). Its working folder is `%LOCALAPPDATA%\pry\webview2` on Windows.
6. **Only when needed.** The web engine starts only when a page opens, and only after pry's window is visible, so text, hex and media files start exactly as before.

The CSP, sent with every response:

```
default-src 'none'; script-src 'none'; img-src 'self' data:; media-src 'self' data:;
style-src 'self' 'unsafe-inline'; font-src 'self' data:; frame-src 'self'; form-action 'none'; base-uri 'none'
```

## MHTML

An `.mht` is a MIME `multipart/related` file: the page, then each stylesheet, image and font it used, each with its original URL (`Content-Location`) or a `Content-ID`.

- Parts are decoded from base64 or quoted-printable.
- The page is the first `text/html` part. It's served at its own original path (e.g. `/blog/post.html`), so its relative links resolve to the right parts.
- Same-site parts are looked up by path. Absolute URLs and `cid:` references in html and css parts are rewritten to `/__mht/<n>`, longest URL first. A URL is only rewritten where it ends at a URL boundary, so a page URL that's a prefix of other URLs doesn't mangle them.
- An archive that doesn't parse opens as text, with a line saying so.

## The bar

Quick actions for a page: **zoom** (the same steps and keys as text, applied with the engine's zoom) and **`source`**, which shows the markup in the text view. From there `page` goes back. Ctrl+H shows hex. See [quick-actions.md](quick-actions.md).

pry's own shortcuts keep working while the page has focus: Ctrl+W/Q, Ctrl+E, Ctrl+H, Ctrl+Left/Right, Ctrl+= / - / 0, F10, F11, Esc. On Windows they're caught with WebView2's `AcceleratorKeyPressed`. The page keeps everything else, so Ctrl+F (find), Ctrl+C, Ctrl+A and Ctrl+P (print) work as in a browser. A file dropped onto the page opens in pry, and the page doesn't navigate to it.

## Speed

Windows, release build, same laptop as the README's speed table (`--bench`, `page_loaded` mark):

| | Window visible | Page ready |
| --- | --- | --- |
| html, svg, mht | 285–350 ms (same as text) | 850–1010 ms |

The gap is WebView2 starting its browser processes. Resident mode (planned next) keeps them warm.

## Not in v0.2

- Scripts, even as an opt-in toggle.
- Remote resources, even as an opt-in "load images".
- Printing to PDF from the bar. Ctrl+P works inside the page.
