#!/usr/bin/env python3
"""A style's private corpus: its audio/ and its manifest, which lists each
track's file and sha256. The judge, the study's split and `targets.sh` read a
corpus through it alike, in the standard library alone so `test_corpus.py`
runs it with no venv. Run as a script, it prints each track's path:

  corpus.py REFS/STYLE
"""

import hashlib
import json
import sys
from pathlib import Path

MANIFEST = "manifest.json"


def digest(path):
    """`path`'s sha256, or None where no file is."""
    if not path.is_file():
        return None
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def verified(corpus):
    """Each track of `corpus` in its manifest's order, its path and sha256,
    once its file matches the manifest's; refuses the corpus otherwise."""
    found = []
    for i, track in enumerate(json.loads((corpus / MANIFEST).read_text())["tracks"]):
        path = corpus / "audio" / track["file"]
        sha = digest(path)
        # by index: the corpus's names are private, and a log is pasted
        if sha is None:
            sys.exit(f"reference {i} of {corpus.name}'s manifest is missing; refusing the corpus")
        if sha != track["sha256"]:
            sys.exit(f"reference {i} of {corpus.name}'s manifest doesn't match its sha256; refusing the corpus")
        found.append((path, sha))
    return found


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    for path, _ in verified(Path(sys.argv[1])):
        print(path)


if __name__ == "__main__":
    main()
