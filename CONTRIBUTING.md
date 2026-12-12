# Contributing

The Rust edition in `rust/` is the only tracked application. The former
Python/PySide6 edition is no longer maintained here.

## Development setup

```bash
git clone https://github.com/0xra0/bethesda-strings-editor
cd bethesda-strings-editor/rust
cargo build --release
cargo run --release -p bs-gui
```

Rust stable (1.82+) is required. On Debian/Ubuntu install
`libasound2-dev pkg-config` before building — `rodio` needs ALSA headers.

## Tests and lint

```bash
cd rust
cargo test --workspace          # 678 passed, 2 ignored
cargo clippy --workspace --all-targets
cargo doc --workspace --no-deps
cargo fmt --all                 # optional local formatting
```

CI runs tests and Clippy on Ubuntu and Windows, and builds the API docs for
GitHub Pages. Tests use synthetic file bytes plus the word lists and Starfield
font faces tracked under `data/`; no game install is needed.

## Backends

`claude-*` model names use the Claude API or the local Claude Code CLI.
Everything else is sent to a local OpenAI-compatible Strata server at
`http://127.0.0.1:8087/v1` by default. Do not reintroduce an Ollama code path —
Strata replaced it deliberately. Claude keys prefer the OS keyring; the
encrypted-file fallback and the Python `secrets.bss` format are import paths.

## UI translations

Source catalogues are `rust/i18n-source/*.ts`. After editing one, regenerate
the JSON files the GUI reads:

```bash
python3 scripts/export_ui_translations.py
```

`scripts/translate_missing_ui.py` can draft new strings through local Strata;
review its output before committing.

## Releases

Pushing a `v*` tag runs `.github/workflows/release.yml`: it builds Linux,
Windows and macOS packages, signs `SHA256SUMS` with GPG, publishes a GitHub
release, and — if the NexusMods secrets are configured — uploads the Linux and
Windows zips to the existing mod page. Dry runs through
`workflow_dispatch` can only create drafts.

## Repository layout

| Path | Purpose |
|---|---|
| `rust/crates/bs-core` | Pure parsers: strings files, ESP/ESM, VMAD, BA2, TXT, XML, diffs, fonts/UI geometry |
| `rust/crates/bs-gui` | eframe app, translation pipeline, QC, backends, settings and tools |
| `rust/i18n-source` | Qt-era `.ts` translation sources |
| `data`, `resources`, `packaging` | Runtime assets and installer inputs |
| `ci` | Release-only NexusMods upload helper |
