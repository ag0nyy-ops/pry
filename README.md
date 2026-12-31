<p align="center"><img src="assets/icons/pry-256.png" width="128" alt="pry's icon"></p>

# pry

A fast opener for any file. Native apps for macOS and Windows. Open source.

- **Any file opens:** media players for audio and video, viewers for what has one, and a text or hex view with file details for everything else.
- **Edit code and config:** any text file, including `.env` and dotfiles, saved in its own encoding and line endings. [Editor](docs/editor.md)
- **Scrub and chop:** drag through a video, mark a start and an end, save that part as a new file. [Timeline](docs/timeline.md)

| Platform | Folder |
|----------|--------|
| macOS    | [`macos/`](macos/) |
| Windows  | [`windows/`](windows/) |

## Status

**v0.1 on both platforms:** media playback with an audio waveform, and a memory-mapped text and hex view for everything else. Both open a window in under 300 ms. The HTML viewer, converter, image viewer, archives, documents and a code editor are in progress on their own branches.

## Build

- **macOS** (Swift, SwiftUI + AppKit): `cd macos && scripts/fetch-deps.sh && scripts/bundle.sh`. Full steps in [`macos/README.md`](macos/README.md).
- **Windows** (Rust): `cd windows`, `./scripts/fetch-deps.ps1`, then `cargo build --release`. Full steps in [`windows/README.md`](windows/README.md).

Third-party binaries (VLCKit, libmpv, ffmpeg) are fetched at build time and never committed.

## License

The code is under the [MIT License](LICENSE): copy it, change it, ship it.

The name "pry" and the pry icon are **not** covered by that license. Forks must not use the name "pry" or its icon. See [TRADEMARK.md](TRADEMARK.md).

Third-party software pry uses, its licenses, and what still blocks a release: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
