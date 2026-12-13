"""Verify that all bundled language catalogs define the same complete messages."""
from collections import Counter
import json
from pathlib import Path
import re


def unique_entries(entries):
    catalog = {}
    for key, value in entries:
        if key in catalog:
            raise ValueError(f"Duplicate language key: {key}")
        if not isinstance(value, str) or not value.strip():
            raise ValueError(f"Invalid language value: {key}")
        catalog[key] = value
    return catalog


def validate(reference, translation):
    if reference.keys() != translation.keys():
        missing = sorted(reference.keys() - translation.keys())
        unexpected = sorted(translation.keys() - reference.keys())
        raise ValueError(f"Language keys differ. Missing: {missing}. Unexpected: {unexpected}")
    for key in reference:
        names = r"\{(\w+)\}"
        if Counter(re.findall(names, reference[key])) != Counter(re.findall(names, translation[key])):
            raise ValueError(f"Language placeholders differ: {key}")


if __name__ == "__main__":
    directory = Path(__file__).resolve().parents[1] / "src/i18n"
    english, korean = (
        json.loads((directory / f"{locale}.json").read_text(), object_pairs_hook=unique_entries)
        for locale in ("en", "ko")
    )
    validate(english, korean)
    print(f"PASS {len(english)} language keys and placeholders")
