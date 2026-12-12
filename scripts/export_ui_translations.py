#!/usr/bin/env python3
"""Export the Rust UI .ts catalogues as JSON.

The Qt-era source files are now kept under `rust/i18n-source/`; egui reads the
generated JSON catalogs. Regenerate after editing any .ts file.
"""
from __future__ import annotations

import json
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

LOCALES = ["uk_UA", "de_DE", "es_ES", "fr_FR", "ko_KR", "pl_PL", "cs_CZ"]
ROOT = Path(__file__).resolve().parent.parent


def text_of(element: ET.Element) -> str:
    parts = [element.text or ""]
    for child in element:
        if child.tag == "byte":
            parts.append(chr(int(child.get("value", "0"))))
        else:
            parts.append(text_of(child))
        parts.append(child.tail or "")
    return "".join(parts)


def export(locale: str, out_dir: Path) -> tuple[int, int]:
    ts = ROOT / "rust" / "i18n-source" / f"{locale}.ts"
    if not ts.is_file():
        raise FileNotFoundError(ts)
    root = ET.parse(ts).getroot()
    catalog: dict[str, str] = {}
    for context in root.findall("context"):
        for message in context.findall("message"):
            source_el = message.find("source")
            target_el = message.find("translation")
            if source_el is None or target_el is None:
                continue
            if target_el.get("type") == "unfinished":
                continue
            source = text_of(source_el)
            target = text_of(target_el)
            if not source or not target:
                continue
            # Rust menus do not use Qt's `&` accelerators or always carry the
            # trailing ellipsis, so index the normalized aliases too.
            target = target.replace("&", "")
            variants = {source, source.replace("&", "")}
            plain = variants | {v.rstrip("….") for v in variants}
            for key in plain:
                if key:
                    catalog[key] = target
            # `Theme:` is a useful source for a menu item labelled `Theme`.
            for key in list(plain):
                alias = key.rstrip(":")
                if alias and alias != key:
                    catalog[alias] = target.rstrip(":")
    out = out_dir / f"{locale}.json"
    # Merge over the existing catalog rather than replacing it.
    #
    # The .ts sources are NOT a complete record: the Rust UI gained template
    # strings (trf!/trfp!) and control labels that were written straight into
    # the JSON, so a full regeneration silently deleted ~185 translations per
    # locale on every run. Keys present in both are refreshed from the .ts
    # (which stays authoritative for what it covers); keys only in the JSON are
    # preserved.
    existing: dict[str, str] = {}
    if out.is_file():
        try:
            existing = json.loads(out.read_text(encoding="utf-8"))
        except (json.JSONDecodeError, OSError) as exc:
            # Refuse rather than clobber: a corrupt catalog is recoverable, a
            # silently overwritten one is not.
            raise SystemExit(f"{out}: cannot read existing catalog ({exc}); refusing to overwrite")
    preserved = sum(1 for k in existing if k not in catalog)
    existing.update(catalog)
    out.write_text(
        json.dumps(existing, ensure_ascii=False, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    return len(existing), preserved


def main() -> int:
    out_dir = ROOT / "rust" / "crates" / "bs-gui" / "i18n"
    out_dir.mkdir(parents=True, exist_ok=True)
    for locale in LOCALES:
        count, preserved = export(locale, out_dir)
        print(f"{locale}: {count} entries ({preserved} preserved from JSON only)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
