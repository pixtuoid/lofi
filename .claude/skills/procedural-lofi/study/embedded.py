"""The file of the references' embeddings `stemfad.py` keeps, in the standard
library alone so `test_embedded.py` runs it without the judge's image."""


def flattened(frames, prefix):
    """The embeddings `frames`, by track and stem, of the tracks whose keys
    start with `prefix`, keyed `KEY/STEM`, as one file holds them."""
    return {f"{key}/{stem}": rows for key, stems in frames.items() if key.startswith(prefix) for stem, rows in stems.items()}


def nested(stored, keys=None):
    """The embeddings `flattened` stored, by track and stem again, of the
    tracks `keys` lists, or of every track with no list."""
    frames = {}
    for name, rows in stored.items():
        key, stem = name.rsplit("/", 1)
        if keys is None or key in keys:
            frames.setdefault(key, {})[stem] = rows
    return frames
