"""Splits takes into stems on this machine, as `stems.py` does on Modal, over
the middle `stemdistance.MIDDLE_S` of each, which is all a stem's FAD reads,
for `score.sh --fad`:

  localsplit.py OUT WAV...

It runs in an environment of `stemsplit.LOCAL_PACKAGES`, as `score.sh` makes it.
Each take's stems land in OUT/ID/take-NAME, ID the split's
(`stemsplit.local_id`), kept when a split there finished, so a split of other
settings never reads another's stems; OUT/current names this run's.
"""

import sys
from pathlib import Path

import soundfile as sf
import torch

sys.path.insert(0, str(Path(__file__).resolve().parent))
from separate import loaded, separated, written
from stemdistance import MIDDLE_S, middle
from stemsplit import local_id


def main(out, takes):
    device = "mps" if torch.backends.mps.is_available() else "cpu"
    split_id = local_id(device, MIDDLE_S)
    print(f"splitting on {device}", flush=True)
    model = None
    for take in takes:
        dest = out / split_id / f"take-{take.stem}"
        if (dest / "done").exists():
            continue
        model = model or loaded(device)
        data, rate = sf.read(take, dtype="float32", always_2d=True)
        written(dest, separated(model, middle(data, rate), rate, device), model.samplerate)
        print(dest.name, flush=True)
    current = out / "current"
    current.unlink(missing_ok=True)
    current.symlink_to(split_id)


if __name__ == "__main__":
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    main(Path(sys.argv[1]), [Path(f) for f in sys.argv[2:]])
