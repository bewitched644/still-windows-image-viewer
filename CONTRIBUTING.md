# Contributing to STILL

Thank you for considering a contribution. STILL welcomes third-party developers, designers, translators, testers, and technical writers. You do not need to be an existing contributor to open a focused issue or pull request.

## Good ways to contribute

- Reproduce bugs on a supported Windows x64 system and attach minimal, privacy-safe diagnostics.
- Improve decoding coverage, malformed-input handling, colour management, or metadata support.
- Work on GPU presentation, animation timing, accessibility, input handling, or memory efficiency.
- Improve English and Simplified Chinese interface copy and documentation.
- Add deterministic tests for format handling, layout, state transitions, or Windows integration.
- Review installer behavior, packaging reproducibility, and dependency notices.

## Before opening an issue

1. Search existing issues for the same problem.
2. Include the STILL version, Windows version and architecture, and the smallest reproducible set of steps.
3. State whether the input is local or from the online wallpaper catalogue.
4. Remove credentials, personal file paths, private photographs, and unrelated desktop content from logs or screenshots.

Security-sensitive reports should contain only enough detail to establish the issue. Do not publish working exploit code or private user data.

## Development setup

You will need Windows x64, a recent stable Rust toolchain with Rust 2024 edition support, Visual Studio Build Tools with the MSVC compiler and Windows SDK, and Git. STILL 1.0 was validated with Rust and Cargo 1.100.1; record the versions you actually use. See [Build from source](README.md#build-from-source) for the full prerequisites and expected outputs.

```powershell
cargo check --locked
cargo test --locked
cargo clippy --release --locked -- -D warnings
cargo build --release --locked
```

The default release build produces both `target/release/still.exe` and `target/release/still_thumbnail.dll`. The full installer is optional and requires the production app and DLL, the small standalone uninstaller, and the setup executable, in that order:

```powershell
cargo build --release --locked
cargo build --release --locked --features installer --bin still-uninstaller
cargo build --release --locked --features installer --bin still-setup
```

The setup executable embeds the three release files at compile time. If any embedded file changes, rebuild it before rebuilding setup. Use a local Cargo cache or registry mirror if your environment cannot reach crates.io. Do not commit caches, build output, credentials, or downloaded test photographs.

## Making a pull request

1. Fork the repository and create a focused branch.
2. Keep a pull request limited to one behavior or cohesive refactor.
3. Explain the user-visible problem, the chosen approach, and any tradeoffs.
4. Add or update tests when behavior changes. Pure visual preference changes should include a privacy-safe comparison image or a precise description.
5. Run the checks below and report any platform or manual verification you could not perform.
6. Sign off your commits with `git commit -s` to certify that you have the right to submit the contribution under the project license.

Recommended validation:

```powershell
cargo check --locked
cargo test --locked
cargo clippy --release --locked -- -D warnings
cargo build --release --locked
```

Format only the Rust files you changed:

```powershell
rustfmt --edition 2024 path\to\changed_file.rs
```

## Code and product guidelines

- Preserve the local-first, read-only treatment of user originals. Export must write a new file and refuse to overwrite.
- Keep blocking file, decoder, and network work off the UI thread. Bound memory and cancel or discard stale work when scope changes.
- Respect the Exhibition/Minimal, wallpaper, album, and settings visual contracts described in the source comments.
- User-visible strings belong to the interface localization system; avoid new hard-coded UI copy.
- Do not reintroduce removed online providers, machine-wide registry writes, hidden uploads, or credential handling in the client.
- Do not commit third-party source snapshots, commercial fonts, unlicensed screenshots, or personal benchmark captures.

## License of contributions

STILL is dual-licensed under MIT OR Apache-2.0. Unless you explicitly state otherwise, contributions intentionally submitted for inclusion are provided under the same dual-license terms. By signing off a commit you also confirm that you have the right to submit it. Existing third-party components remain under their own licenses in `THIRD_PARTY_NOTICES.txt` and `assets/tools/`.

## Review and conduct

Reviews focus on correctness, maintainability, performance, accessibility, and respect for user data. Be direct and constructive. Harassment, discriminatory language, doxxing, or publishing another person’s private information is not acceptable.
