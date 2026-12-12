# Repository guidance

This repository contains **one application**: the Rust edition of Bethesda
Strings Editor. The former Python/PySide6 edition is no longer tracked; its
files may still exist locally but are ignored.

## Layout

| Path | Purpose |
|---|---|
| `rust/` | Cargo workspace: `bs-core` (pure parsers) and `bs-gui` (eframe/egui app) |
| `rust/i18n-source/` | Qt-era `.ts` catalogues, source of truth for the seven UI locales |
| `rust/crates/bs-gui/i18n/` | Generated JSON catalogs read by the GUI at runtime |
| `data/` | Word lists and bundled Starfield font faces used at runtime/tests |
| `resources/`, `packaging/` | Icons, installer/app-bundle inputs |
| `ci/` | Release-only NexusMods upload helper (not part of the app) |
| `scripts/` | Rust packaging and i18n tooling |

## Commands

Run everything from `rust/`:

```bash
cargo build --release
cargo test --workspace
cargo clippy --workspace --all-targets
cargo fmt --all
cargo run --release -p bs-gui
```

Regenerate the UI catalogs after editing any `.ts` file:

```bash
python3 scripts/export_ui_translations.py
```

## Notes

- The local inference backend is **Strata** (OpenAI-compatible
  `/v1/chat/completions`), not Ollama. `claude-*` model names route to the
  Claude API or the local Claude Code CLI.
- Custom themes are JSON color sets; Qt QSS is not supported by egui.
- Preserve game files: translation outputs should be written to separate paths.
- Release artifacts and GitHub/NexusMods publishing are driven by
  `.github/workflows/release.yml` on `v*` tags.
