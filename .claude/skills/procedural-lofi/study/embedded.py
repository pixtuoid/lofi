"""The file of the references' embeddings `stemfad.py` keeps, in the standard
library alone so `test_embedded.py` runs it without the judge's venv."""


def flattened(frames):
    """The embeddings `frames`, by track and stem, keyed `KEY/STEM`, as one
    file holds them."""
    return {f"{key}/{stem}": rows for key, stems in frames.items() for stem, rows in stems.items()}


def nested(stored):
    """The embeddings `flattened` stored, by track and stem again."""
    frames = {}
    for name, rows in stored.items():
        key, stem = name.rsplit("/", 1)
        frames.setdefault(key, {})[stem] = rows
    return frames
