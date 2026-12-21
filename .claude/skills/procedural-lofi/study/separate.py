"""How a track's audio splits into stems: every setting and step that decides
a stem's samples, so these bytes are a source of the split's ID
(`stemsplit.SOURCES`). `split.py` runs it."""

import json

import numpy as np
import soundfile as sf
import torch
from demucs.apply import apply_model
from demucs.audio import convert_audio
from demucs.pretrained import get_model
from stemsplit import POWERS

# Rouard et al., ICASSP 2023; "achieves a SDR of 9.00 dB on the MUSDB HQ test
# set" (https://github.com/facebookresearch/demucs)
MODEL = "htdemucs_ft"
# apply_model offsets the mix by an unseeded random draw per shift and averages
# the shifts (https://github.com/facebookresearch/demucs/blob/v4.0.1/demucs/apply.py#L206-L218):
# one shift averages nothing, so it only made two splits of one take differ,
# and a card read the draw as the sound
SHIFTS = 0
OVERLAP = 0.25
# Apple's GPU, so a corpus splits in a fraction of the CPU's time (the commit
# that set it records both)
DEVICE = "mps"


def loaded():
    """`MODEL`, on `DEVICE`, for inference."""
    return get_model(MODEL).to(DEVICE).eval()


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
