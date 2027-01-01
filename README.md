# STILL · 静帧 — Aesthetic, High-Performance Windows Image Viewer

**An aesthetic, high-performance local image viewer for Windows — built in Rust with GPUI.**

STILL is built around two equal priorities: **visual refinement and engineering performance**. Viewing a photograph should feel calm, deliberate, and gallery-like, yet never slow or heavy. Editorial typography, restrained motion, carefully tuned materials, and a native GPU presentation layer shape the experience; bounded decoding, lazy thumbnail hydration, viewport-aware detail rendering, and a local-first architecture make that beauty responsive in everyday use.

[Download the latest release](https://github.com/bewitched644/still-windows-image-viewer/releases/latest) · [Report an issue](https://github.com/bewitched644/still-windows-image-viewer/issues) · [Contributing](CONTRIBUTING.md)

## Preview

### Exhibition mode

![STILL Exhibition mode showing a photograph, reading details, RGB histogram and thumbnail tray](docs/screenshots/exhibition-en.png)

### Albums

![STILL Albums mode showing the gallery wall, framed photographs and collection names](docs/screenshots/album-en.png)

## Why STILL

- **Beauty in every detail.** Exhibition and Minimal modes, editorial layouts, restrained motion, carefully tuned glass and wall materials, and bilingual typography make image browsing feel composed rather than utilitarian.
- **Performance you can feel.** A local-first pipeline, lazy thumbnail hydration, bounded decoding, viewport-aware detail rendering, GPU presentation, and a shared animation clock keep interaction immediate while memory stays predictable.
- **Local by design.** Files are decoded on your machine. Viewing does not upload your personal photos, and original files are treated as read-only. Export always writes a new file.
- **A gallery, not just a viewport.** Wallpapers, albums, framed prints, editorial typography, and a circular cover-flow viewer make browsing a collection feel deliberate rather than utilitarian.
- **Built for real Windows workflows.** Current-user installation, file associations, Explorer thumbnail integration, drag-and-drop, same-folder navigation, and a portable build are first-class parts of the product.
- **Ready for global users.** The interface supports English and Simplified Chinese.

## Highlights

### Viewing experience

- Exhibition and Minimal viewing modes with two languages: Simplified Chinese and English.
- A clean first-run state that opens the first photograph without loading placeholder samples.
- Real-resolution inspection with zooming and panning while keeping ordinary viewing memory-conscious.
- Image details, colour histogram, EXIF/orientation handling, animation playback, and read-only inspection for advanced formats.
- Slideshow, full-screen presentation, view rotation and flipping, favourites, recent sessions, and remembered window geometry.

### Image engine

STILL's `still_core` engine handles a broad range of everyday and specialist image formats, including JPEG, PNG, WebP, GIF, BMP, TIFF, QOI, AVIF, HEIC/HEIF, JPEG XL, JPEG 2000, HDR, OpenEXR, PSD, SVG, and camera RAW formats. Support varies by format: some formats are intended for read-only inspection rather than export.

The renderer combines a CPU decode pipeline with a native GPU presentation layer. Large or uncompressed images use bounded viewport-oriented decoding and streaming paths instead of eagerly materialising every pixel.

### Albums and thumbnail tray

- Built-in and imported albums with adaptive gallery walls, framed prints, cover imagery, and staggered editorial detail layouts.
- A bottom thumbnail tray with adjustable size and spacing, focus-aware cropping, automatic centring, keyboard navigation, and wheel paging.
- Animated transitions driven by the shared frame clock rather than independent background timers.

### Wallpapers

- A calm gallery organised into desktop **16:9** and portrait phone collections.
- Five category covers for each device family; selecting a cover opens a seven-slot circular viewer directly.
- Preview images load in parallel, and rotation reuses resident textures while incrementally fetching only newly exposed previews.
- Original downloads are verified before being written with create-new naming. Existing files are never overwritten.

> **Online wallpaper status:** the current online catalogue is a reviewed remote collection used for evaluation and staged distribution. Some endpoints use a temporary HTTP test domain. Offline viewing, album, tray, and export features do not depend on it. See the release notes for current limitations.

### Windows integration

- Per-user installer with an uninstaller registered in Windows **Installed apps**.
- Start menu and desktop shortcuts, optional current-user file association, and no machine-wide HKLM writes.
- `still_thumbnail.dll` provides native Explorer thumbnails for PSD/PSB/PDD files without rendering layers.
- A portable ZIP contains the executable, DLL, runtime assets, notices, and usage notes.

## Download

Download ready-to-use Windows x64 builds from [GitHub Releases](https://github.com/bewitched644/still-windows-image-viewer/releases/latest).

- **Installer:** `STILL-1.0-windows-x64-setup.exe` — installs for the current user and registers an uninstall entry.
- **Portable:** `STILL-1.0-windows-x64-portable.zip` — extract and run `still.exe`.
- Verify downloads with the SHA-256 checksums published alongside each release.

The current builds are not Authenticode-signed, so Windows SmartScreen may show an unknown-publisher warning.

## Platform status

- Primary target: **Windows x64** with DirectComposition and GPUI.
- Windows 10 and early Windows 11 use a legacy association fallback that still needs validation on physical Windows 10 hardware.
- Windows 7/8, Windows ARM64, and 32-bit Windows are not supported targets for 1.0.
- The application UI is bilingual, while some community and release documentation is maintained in Chinese during the 1.0 transition. English documentation and contributor guides are being expanded.

## Build from source

STILL 1.0 is built and validated on Windows x64 with the MSVC target. You need:

- Windows 10 or later, x64. The published 1.0 build targets Windows 11 x64; some legacy Windows 10 shell paths still need validation on physical hardware.
- Stable Rust and Cargo for `x86_64-pc-windows-msvc`, including Clippy and Rustfmt. Version 1.0 was built with `rustc 1.100.1` and `cargo 1.100.1`; there is no pinned `rust-toolchain.toml`, so record the versions you use.
- Visual Studio Build Tools with the MSVC C++ build tools and Windows SDK.
- Git and network access to fetch the crates locked in `Cargo.lock`, or an equivalent local Cargo cache or mirror.

Run these commands in PowerShell; the first two obtain the repository and enter its root:

```powershell
git clone https://github.com/bewitched644/still-windows-image-viewer.git
Set-Location still-windows-image-viewer

cargo check --locked
cargo test --locked
cargo clippy --release --locked -- -D warnings
cargo build --release --locked
```

The default release build produces both runtime files:

```text
target/release/still.exe
target/release/still_thumbnail.dll
```

Keep them in the same directory. To run the unpackaged development build directly:

```powershell
.\target\release\still.exe
```

Format only the Rust files you changed, for example:

```powershell
rustfmt --edition 2024 path\to\changed_file.rs
```

### Build the Windows installer

The installer is optional and is not compiled by ordinary builds or tests. Its setup binary embeds three already-built release files at compile time, so build them in this order:

```powershell
cargo build --release --locked
cargo build --release --locked --features installer --bin still-uninstaller
cargo build --release --locked --features installer --bin still-setup
```

Expected outputs under `target/release/` are `still.exe`, `still_thumbnail.dll`, `still-uninstaller.exe`, and `still-setup.exe`. Rebuild the release app and the uninstaller before rebuilding setup whenever any embedded file changes; replacing only the outer executable does not update the copies already embedded in an installer.

The binaries produced from source are unsigned by default. The official release assets are assembled and published from a Windows x64 build machine; the repository does not currently include an automated installer or release workflow. Use a local Cargo cache, mirror, or `--offline` only after dependencies are available locally; never commit caches, `target/`, credentials, or downloaded photographs.

## Contributing

Third-party developers, designers, translators, testers, and documentation contributors are welcome.

Useful areas include:

- GPU presentation, animation timing, and rendering quality.
- Additional image formats, metadata, colour management, and decoder robustness.
- Accessibility, keyboard workflows, localization, and English documentation.
- Windows packaging, signing, installer reliability, and shell integration.
- Automated tests, reproducible builds, and performance profiling.

Read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request. Bug reports and focused feature proposals can be filed through [GitHub Issues](https://github.com/bewitched644/still-windows-image-viewer/issues). Please avoid attaching private photographs, credentials, or unreviewed full-desktop screenshots.

## License

Original STILL source code and project-owned materials are dual-licensed under either of:

- [MIT License](LICENSE-MIT)
- [Apache License 2.0](LICENSE-APACHE)

at your option. Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the project is provided under the same dual-license terms.

Third-party components remain under their own licenses. See [THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt) and the license/NOTICE files under `assets/tools/` for the complete production notice set.

## Trademarks and assets

STILL, 静帧, and the project’s original brand assets identify this project. The open-source license does not grant permission to imply endorsement or to present a modified build as the official STILL release. Third-party names and marks belong to their respective owners.

---

**STILL — This moment, still.**
