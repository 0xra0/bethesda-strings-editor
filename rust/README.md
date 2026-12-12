# Bethesda Strings Editor — Rust edition

The sole application in this repository: **egui + wgpu + eframe**. It began as
a behavioural port of the earlier Python editor and is now the maintained
implementation.

```bash
cargo build --release
cargo test --workspace            # 647 passed, 2 ignored
target/release/bs-gui             # or: bs-gui path/to/file.strings
bs-gui --register-file-types      # per-user .strings/.esp/.ba2 association
```

## Crates

| crate | contents |
|---|---|
| `bs-core` | pure parsing library, no GUI: strings files, ESP/ESM, VMAD, BA2, TXT, XML, version/mod diffs, validation, official-TM mining, SWF/font/width analysis, voice index |
| `bs-gui` | the eframe app: table editor, prompt system, term protector, quality checks, glossary, translation memory, backends, settings/tools windows |

## Feature status

### Parsing (bs-core) — complete

* `.strings` / `.dlstrings` / `.ilstrings` read + write, with the three
  **independent ID spaces** kept separate (`triplet`).
* ESP/ESM extraction and write-back **aligned by occurrence** through one shared
  predicate; VMAD parse/risk-classify/byte-splice; BA2 (GNRL) read/repack; TXT.
* `version_diff` (ID-keyed) and `esp_diff` (FormID-keyed mod-update migration).
* `strings_validator` (missing/empty/incomplete/orphan/ok), `official_tm_miner`
  (zero-AI TM + glossary from the game's own localisations).
* Fonts and UI geometry: SWF twips primitives, `font_checker` (DefineFont2/3 +
  TTF `hmtx` + `fontconfig.txt`), `swf_widgets` (DefineEditText bounds, margins,
  clip behaviour, DECLARED-vs-DERIVED font sizes, large-font variant pairing with
  a four-outcome `VariantOutcome`), `width_fit` (exact EM-advance measurement,
  `Confidence::{Measured,Derived,Estimated}`).
* `wwise_voice`: FormID → original `.wem` clip inside `*Voices*.ba2`, decoded
  through `vgmstream-cli` and cached.

### Application (bs-gui)

* Table editing, filtering, per-row editor, Approve / Clear / next-untranslated /
  apply-to-identical, content-type column.
* **Full three-layer prompt system**: universal rules, per-target-language style
  rule, source/pair notes, per-pair examples, tuning dials, per-language style
  override, global addendum, player-gender directive, fix-mode proofreader
  prompt.
* **Term protector v3** in the per-string pipeline: protect → call → restore →
  strip AI noise, with the per-string glossary snippet injected in the same
  place the prompt builder puts it.
* **Backend: Strata** — the local server in `/mnt/ssd/Strata`
  (`run-strata-qwen4.sh`, port 8087) serving **qwen4-35b** for both translation
  and the AI quality check. It speaks the OpenAI specification, so the client is
  a `/v1/chat/completions` call; `chat_template_kwargs.enable_thinking=false`
  keeps the reasoning pass out of a translation, and the batch pool primes the
  server's single-sequence FIFO. Claude API (prompt caching, 429/5xx backoff) and
  the Claude Code CLI remain available for `claude-*` model names only.
* **Live check against the real server**: `cargo run --release --example
  strata_smoke -- "<file>.STRINGS" 5` loads a real game file with `bs-core`,
  translates with the production prompt stack, runs the mechanical QC and then
  one AI quality check — the same three paths the GUI uses.
* **Tools window tabs**: UI Width-Fit, Glyph Coverage, Validate Folder, VMAD
  Scripts, Version Diff, Official TM, ESP Migration, Voice / Speaker, Plugin
  Validator (xEdit checks + Localized-flag patcher), Batch Folder (retranslate
  a whole directory in place).
* **Translation cache** keyed on model+pair+text, so a paid-for answer is never
  paid for twice; **advanced search** and **term discoverer**.
* **GUI drive harness**: `scripts/drive_gui.py` runs the real window under Xvfb
  and clicks it using OCR (tesseract) coordinates — no vision model. Use it to
  check a menu, a batch and a save without a human at the keyboard.
* **Quality checks**: tags, empty/untranslated, encoding, length, newlines,
  language leak, repetition, whitespace frame, numbers/URLs, quotes, brackets,
  leaked protected-term placeholders (`PLACEHOLDER_LEAK`), glossary mismatch,
  Korean particles (조사) with both-form and 받침 checks,
  Ukrainian gender agreement, spelling (hunspell/aspell), plus mechanical
  auto-fix and a browsable results window.
* **AI quality check** (`qcgemma4-st`): the model's own VERDICT block is parsed
  with last-verdict-wins semantics so chain-of-thought is never mistaken for the
  conclusion.
* **Pre-translation estimator**: 0–100 complexity before any model call, with
  feature weights that learn from manual corrections.
* **Lore RAG**, **macros**, **consistency checker**, **diff viewer**, **sessions
  + crash recovery**, **audit log** (metadata only), **Claude chat panel**
  (fenced-block "use as translation"), **NexusMods client** (GraphQL + REST,
  OLD_VERSION/ARCHIVED filtered), **speaker map**, **voice index**.
* **Glossary**: JSON/CSV/TBX I/O, chunked word-boundary search, project
  shadowing, prompt snippets, validation, editor window.
* **Translation memory**: exact ID → exact source → fuzzy (digit-run guarded),
  JSON snapshot, browser window.
* **Sessions** with persisted filter/selection/translations and a rolling
  autosave offered back after an unclean exit.
* **Tools window**: UI width-fit, glyph coverage, translation-folder validation,
  VMAD script properties, version diff, official-TM mining, ESP migration,
  voice/speaker lookup.
* Word-level/character-level diff viewer, consistency checker with
  make-canonical, settings window (backend, languages, encoding, gender, prompt
  dials/override/addendum, appearance).

### Packaging

* `scripts/package.sh [target]` — portable zip (binary + bundled Starfield
  fonts + licence), the `cargo` counterpart of the PyInstaller dist layout.
* `packaging/windows/installer.nsi` — per-user NSIS installer (built and
  verified with makensis, even from Linux against a mingw cross-compile):
  ProgIDs per MIME type matching `file_associations::PROG_IDS`, OpenWithProgids
  always, the extension default only behind the "Set as default handler"
  component, HKCU-only, uninstaller included.
* `packaging/macos/make_app.sh` — `.app` bundle (Info.plist with the five
  document types, fonts in Resources); codesign runs only on a Mac.
* Debian: `[package.metadata.deb]` in `crates/bs-gui/Cargo.toml` (`cargo deb`).
* Release CI: `.github/workflows/release.yml` gained a `build-rust` matrix
  (ubuntu / windows / macos-14) that runs the same scripts — portable zips, the
  NSIS installer (`/DBINDIR` points at the native MSVC build), the `.app`
  bundle — and feeds them into the existing GPG-signed release. Artifact names
  carry a `rust-` marker so they cannot collide with the PyInstaller ones.

### Not ported yet

Nothing load-bearing.

## Tests

`cargo test` — 593 tests across both crates. The ports pin the same contracts as
the Python suite: occurrence alignment, VMAD byte splicing, triplet separation,
font metrics against the committed Starfield faces, widget variant pairing,
official-TM alignment, glossary/TBX round-trips, prompt register rules, dials,
player gender, term-protector tokens, quality codes, Korean particle arithmetic,
Ukrainian gender agreement, speaker-map layers, the estimator's learning curve,
lore retrieval, macro replay, session/crash recovery, audit-log shape, the
chat block extractor, the AI-QC verdict parser, the diff script's losslessness
and the NexusMods response shaping.
