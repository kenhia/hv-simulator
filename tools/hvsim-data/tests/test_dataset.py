"""write_json_like: a tool rewrite keeps the file's own escaping (Sprint 053)."""

from __future__ import annotations

import json
import pathlib

from hvsim_data.dataset import write_json_like


def test_write_json_like_keeps_each_files_escaping(tmp_path: pathlib.Path) -> None:
    doc = {"name": "Hélène", "dash": "1900–1901"}
    escaped, raw, new = tmp_path / "a.json", tmp_path / "b.json", tmp_path / "c.json"
    escaped.write_text(json.dumps(doc, indent=2) + "\n")
    raw.write_text(json.dumps(doc, indent=2, ensure_ascii=False) + "\n")
    for p in (escaped, raw, new):
        write_json_like(p, {**doc, "x": 1})
    assert "\\u00e9" in escaped.read_text() and "é" not in escaped.read_text()
    assert "é" in raw.read_text() and "\\u00e9" not in raw.read_text()
    assert "é" in new.read_text()  # a new file is raw UTF-8, like `author` writes
