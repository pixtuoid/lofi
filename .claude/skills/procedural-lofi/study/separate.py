"""How a track's audio splits into stems: every setting and step that decides
a stem's samples, so these bytes are a source of the split's ID
(`stemsplit.SOURCES`). `split.py` runs it."""

import json
from pathlib import Path

import numpy as np
import soundfile as sf
import torch
import yaml
from demucs.apply import BagOfModels, apply_model
from demucs.audio import convert_audio
from demucs.hf import load_safetensors_model
from huggingface_hub import snapshot_download
from stemsplit import POWERS

# Rouard et al., ICASSP 2023; "using sparse attention kernels to extend its
# receptive field and per source fine-tuning, we achieve state-of-the-art 9.20
# dB of SDR" (https://github.com/adefossez/demucs/blob/v4.1.0/README.md)
MODEL = "htdemucs_ft"
# the weights demucs loads for `MODEL`, at a revision, since `get_model` takes
# the repo's head
# (https://github.com/adefossez/demucs/blob/v4.1.0/demucs/hf.py#L101-L104),
# which would change the stems under one split's ID
WEIGHTS = ("adefossez/HTDemucs-ft", "d74ac89c3a1e874fc78f152555cf4d8533f06cd4")
# apply_model offsets the mix by an unseeded random draw per shift and averages
# the shifts (https://github.com/adefossez/demucs/blob/v4.1.0/demucs/apply.py#L237-L254):
# one shift averages nothing, so it only made two splits of one take differ,
# and a card read the draw as the sound
SHIFTS = 0
OVERLAP = 0.25
# Apple's GPU, so a corpus splits in a fraction of the CPU's time (the commit
# that set it records both)
DEVICE = "mps"


def loaded():
    """`MODEL`, at its pinned `WEIGHTS`, on `DEVICE`, for inference."""
    repo, revision = WEIGHTS
    root = Path(snapshot_download(repo, revision=revision))
    bag = yaml.safe_load((root / f"{MODEL}.yaml").read_text())
    models = [load_safetensors_model(root / f"{sig}.safetensors") for sig in bag["models"]]
    return BagOfModels(models, bag["weights"]).to(DEVICE).eval()


def separated(model, path):
    """The audio at `path` as `model`'s stems by name, each frames by
    channels at `model.samplerate`."""
    data, rate = sf.read(path, dtype="float32", always_2d=True)
    wav = convert_audio(torch.from_numpy(data.T), rate, model.samplerate, model.audio_channels)
    ref = wav.mean(0)
    wav = (wav - ref.mean()) / ref.std()
    with torch.no_grad():
        sources = apply_model(model, wav[None], device=DEVICE, shifts=SHIFTS, split=True, overlap=OVERLAP)[0]
    sources = (sources * ref.std() + ref.mean()).cpu().numpy()
    return {stem: audio.T for stem, audio in zip(model.sources, sources)}


def written(out, stems, rate):
    """Writes `stems` into `out`, each as a FLAC, and their powers into its
    `stemsplit.POWERS`."""
    out.mkdir(parents=True, exist_ok=True)
    powers = {}
    for stem, audio in stems.items():
        sf.write(out / f"{stem}.flac", audio, rate, subtype="PCM_24")
        powers[stem] = float(np.mean(audio**2))
    (out / POWERS).write_text(json.dumps(powers) + "\n")
