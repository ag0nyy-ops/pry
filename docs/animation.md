<!-- pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE -->
# Animation (v0.6, part 1)

## gif, apng, animated webp

These play in the image viewer, looping, with each frame's own delay. 0 ms and 10 ms delays show as 100 ms, like in browsers.

- Decoded frame by frame with the `image` crate, which composites each frame onto the full canvas.
- **Memory cap:** 512 MB for all frames together. Longer animations stop at the cap, and the info line says `frame N of M (of T; the rest is over the memory cap)`. Frames larger than 8192 px a side fall back to a still first frame.
- The bar shows zoom and `pause` / `play` (Space toggles it), in place of the backdrop control. The backdrop setting still applies.

## Lottie (`.json`, `.lottie`)

- A `.json` file is a Lottie animation when it has the keys every Lottie file has (`v`, `fr`, `ip`, `op`, `layers`). A `.lottie` (dotLottie) file is a zip with `animations/*.json`. Capped at 64 MB.
- It plays in the HTML viewer through **lottie-web's "light" build**, pinned to 5.12.2 by SHA-256 in `fetch-deps.ps1`. The light build has **no expression support** (it contains no `eval` and no `new Function`, which was checked), so an animation file is only ever data.
- This is the one page where JavaScript is on, and only pry's own two scripts can run: the player and a one-line starter, both served from pry's origin. Its CSP is `default-src 'none'; script-src 'self'; connect-src 'self'; img-src 'self' data:; style-src 'unsafe-inline'`. The animation is fetched as JSON data. Every other page keeps JavaScript off.
- If `lottie_light.min.js` isn't next to pry.exe, the file opens as text with that reason.

## macOS

Play gif/apng/webp with ImageIO's frame properties (`kCGImagePropertyGIFDictionary` and friends), under the same memory cap. Use the same pinned lottie light player in the locked-down WKWebView, with scripts enabled only for that wrapper page.
