"""Splits takes into stems on this machine, as `stems.py` does on Modal, over
the middle `stemdistance.MIDDLE_S` of each, which is all a stem's FAD reads,
for `score.sh --fad`:

  localsplit.py OUT WAV...

It runs in an environment of `stemsplit.PACKAGES`, as `score.sh` makes it.
Each take's stems land in OUT/take-NAME, kept when a split there finished, and
OUT/split_id names the split, `stemsplit.local_id`'s, which a split on Modal's
GPU never shares.
"""

import sys
from pathlib import Path

import soundfile as sf
import torch

sys.path.insert(0, str(Path(__file__).resolve().parent))
from separate import loaded, separated, written
from stemdistance import MIDDLE_S
from stemsplit import local_id


def main(out, takes):
    device = "mps" if torch.backends.mps.is_available() else "cpu"
    split_id = local_id(device, MIDDLE_S)
    marker = out / "split_id"
    if marker.exists() and marker.read_text().strip() != split_id:
        sys.exit(f"localsplit.py: {out} holds another split's stems; give it a directory of its own")
    out.mkdir(parents=True, exist_ok=True)
    marker.write_text(split_id + "\n")
    model = None
    for take in takes:
        dest = out / f"take-{take.stem}"
        if (dest / "done").exists():
            continue
        model = model or loaded(device)
        data, rate = sf.read(take, dtype="float32", always_2d=True)
        mid, half = len(data) // 2, MIDDLE_S * rate // 2
        written(dest, separated(model, data[max(mid - half, 0) : mid + half], rate, device), model.samplerate)
        print(dest.name, flush=True)


if __name__ == "__main__":
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    main(Path(sys.argv[1]), [Path(f) for f in sys.argv[2:]])
