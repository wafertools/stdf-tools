#!/usr/bin/env python3
"""Adds ?v=VERSION to every script, stylesheet and module the built page refers to, so that a browser never mixes files
kept from an earlier deployment with new ones.

    python3 scripts/stamp.py web VERSION
"""
import pathlib
import re
import sys

root, version = pathlib.Path(sys.argv[1]), sys.argv[2]
# A quoted path to one of the page's own files: './x.js', "style.css", 'stdf_tools_bg.wasm', './help.html'.
REF = re.compile(r"""(['"])((?:\./)?(?:pkg/)?[\w-]+\.(?:js|css|wasm)|\./help\.html)\1""")

count = 0
for path in [*root.glob("*.js"), *root.glob("*.html"), root / "pkg" / "stdf_tools.js"]:
    text = path.read_text()
    def stamp(m):
        global count
        # Only names of files that are there: other quoted names, such as a download's, stay as they are.
        if not (path.parent / m[2]).is_file():
            return m[0]
        count += 1
        return f"{m[1]}{m[2]}?v={version}{m[1]}"
    path.write_text(REF.sub(stamp, text))

if count < 10:
    sys.exit(f"stamp: only {count} references found; the page has changed and this script has not")
print(f"stamp: {count} references marked {version}")
