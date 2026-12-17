"""How a track's audio splits into stems, which `stems.py` runs on Modal's GPU
over a whole take and `localsplit.py` on this machine over the middle
`stemdistance.MIDDLE_S` a stem's FAD reads, so one change to the split reaches both. torch, demucs and
soundfile are imported where they are used."""

import json

from stemsplit import MODEL, OVERLAP, SHIFTS


def loaded(device):
    """`stemsplit.MODEL`, on `device`, for inference."""
    from demucs.pretrained import get_model

    return get_model(MODEL).to(device).eval()


def separated(model, data, rate, device):
    """`data`, frames by channels at `rate`, as `model`'s stems by name, each
    frames by channels at `model.samplerate`."""
    import torch
    from demucs.apply import apply_model
    from demucs.audio import convert_audio

    wav = convert_audio(torch.from_numpy(data.T), rate, model.samplerate, model.audio_channels)
    ref = wav.mean(0)
    wav = (wav - ref.mean()) / ref.std()
    with torch.no_grad():
        sources = apply_model(model, wav[None], device=device, shifts=SHIFTS, split=True, overlap=OVERLAP)[0]
    sources = (sources * ref.std() + ref.mean()).cpu().numpy()
    return {stem: audio.T for stem, audio in zip(model.sources, sources)}


def written(out, stems, rate):
    """Writes `stems` into `out`, each as a FLAC and their powers last into
    `done`, which marks a finished split; returns the powers."""
    import numpy as np
    import soundfile as sf

    out.mkdir(parents=True, exist_ok=True)
    powers = {}
    for stem, audio in stems.items():
        sf.write(out / f"{stem}.flac", audio, rate, subtype="PCM_24")
        powers[stem] = float(np.mean(audio**2))
    (out / "done").write_text(json.dumps(powers) + "\n")
    return powers
