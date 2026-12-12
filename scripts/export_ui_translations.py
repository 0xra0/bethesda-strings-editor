#!/usr/bin/env python3
"""Export the Python .ts catalogues as JSON for the Rust UI.

Qt .qm files are binary and egui has no QTranslator; the source .ts files are
the canonical translations. Regenerate after editing any .ts file.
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


def export(locale: str, out_dir: Path) -> int:
    ts = ROOT / "gui" / "translations" / f"{locale}.ts"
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
    out.write_text(
        json.dumps(catalog, ensure_ascii=False, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    return len(catalog)


def main() -> int:
    out_dir = ROOT / "rust" / "crates" / "bs-gui" / "i18n"
    out_dir.mkdir(parents=True, exist_ok=True)
    for locale in LOCALES:
        count = export(locale, out_dir)
        print(f"{locale}: {count} entries")
    return 0


if __name__ == "__main__":
    sys.exit(main())
