#!/usr/bin/env python3
"""A style's private corpus: its audio/ and its manifest, which lists each
track's file and sha256, a manifest `MANIFESTS` pins by its own. Every reader
of a corpus gets its tracks here, in the standard library alone, so that a
script, a Rust tool and `test_corpus.py` run it with no venv. Run as a script,
it prints each track's path:

  corpus.py REFS/STYLE
"""

import hashlib
import json
import sys
from pathlib import Path

MANIFEST = "manifest.json"
# Each style's corpus, by its manifest's sha256: the directory a reader is
# given is named for its style alone, so another corpus there reads as the
# style's own. A new corpus for a style re-measures targets.json, whose
# entries record the pin their split verified.
MANIFESTS = {
    "asian": "7e58dcdceb462f2c13aaab94b3ec56e3eda1620036dffd680254e622ee4ba5c8",
    "bossa": "bc56b66c01f7370a387a75092b9affbb9404e5b225418c622af234ba7550a0f2",
    "hiphop": "2ac569e652cde6b5b3cb49286cf11d3e06d1259a0d44e33678b2b36cf2eecaf0",
    "house": "62619905bd896b4f1815b40ac62ac2f3982bdfca9a8df69fad0d92598eca90fa",
    "jazz": "8457f992d276010ab8272a804f757ae90c604658cd64617b18135f86db8c3bfd",
    "jazzlofi": "9d87dc8af68ebf7f5c899dee70ceca7449ef2cb1336d98c1e5b6fb0ca4e37ea6",
    "sleep": "dfe2674860484455375b6d78c0b2d3864e37e22556849bb27dafb7c322af2795",
}


def digest(path):
    """`path`'s sha256, or None where no file is."""
    if not path.is_file():
        return None
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def verified(corpus):
    """Each track of `corpus` in its manifest's order, its path and sha256,
    once the manifest is its style's and each file matches it; refuses the
    corpus otherwise."""
    if corpus.name not in MANIFESTS or digest(corpus / MANIFEST) != MANIFESTS[corpus.name]:
        sys.exit(f"{corpus.name}'s manifest isn't there, or isn't the one corpus.MANIFESTS pins; refusing the corpus")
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
