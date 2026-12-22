"""How the judge hears audio and how far apart it hears two: a file's samples,
their mono at a level, through LAION-CLAP's music embedding in fadtk's windows
(https://github.com/microsoft/fadtk), and the Fréchet distance between two sets
of frames. A take, a reference and a stem are heard alike, so every cache built
from what it hears (a corpus's, a take's or a stem's frames) is keyed by
`DIGEST`, beside the system and packages that compute them
(`record.environment`)."""

import functools
import sys
from pathlib import Path

import numpy as np
import pyloudnorm
import soundfile as sf
import torch
import torchaudio
from torchmetrics.image.fid import FrechetInceptionDistance
from transformers import ClapFeatureExtractor, ClapModel

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "judge"))
from record import identity

# LAION-CLAP's music checkpoint, the embedding this judge was ratified on ("CLAP
# and L-CLAP outperform other embeddings for AQ and MQ MOS prediction", §4.4 of
# https://arxiv.org/abs/2311.01616), as transformers' `ClapModel` at a pinned
# revision: a third party's conversion, its audio tensors bit for bit those of
# lukewys/laion_clap's music_audioset_epoch_15_esc_90.14.pt (the commit that
# set it records the comparison). LAION's own conversion holds other weights
# (https://huggingface.co/openmirlab/larger_clap_music, "Why")
WEIGHTS = ("openmirlab/larger_clap_music", "a6e30276b0e2f8a187f05255946c4f09bc144fc3")
# Apple's GPU, the owner's Mac's, so a take embeds in a fraction of the CPU's
# time (the commit that set it records both)
DEVICE = "mps"
# fadtk's windows of a take start this far apart
# (https://github.com/microsoft/fadtk/blob/6f815282007288a7165d037a95dacd6d783b6f32/fadtk/model_loader.py,
# `CLAPLaionModel._get_embedding`)
HOP_S = 1
# fadtk's resampler to a model's rate, `load_audio` in its fad.py
RESAMPLE = {
    "lowpass_filter_width": 64,
    "rolloff": 0.9475937167399596,
    "resampling_method": "sinc_interp_kaiser",
    "beta": 14.769656459379492,
}

INT16_MAX = np.iinfo(np.int16).max

# reference tracks left out of a corpus's frames, so their own per-song
# FAD shows what real lofi scores (the controller's proposal)
HOLDOUT = 12

# these bytes decide a frame, and what is built from frames, as much as the
# audio does
DIGEST = identity((Path(__file__),))


class Clap:
    """LAION-CLAP's music model on `device`."""

    def __init__(self, device):
        repo, revision = WEIGHTS
        self.device = device
        self.extractor = ClapFeatureExtractor.from_pretrained(repo, revision=revision)
        self.model = ClapModel.from_pretrained(repo, revision=revision).to(device)
        self.sr = self.extractor.sampling_rate

    def frames(self, wav):
        """The embedding of each of `wav`'s `windows`, a mono signal at `sr`."""
        cut = windows(wav, self.extractor.nb_max_samples, HOP_S * self.sr)
        inputs = (self.extractor(w, sampling_rate=self.sr, return_tensors="pt").to(self.device) for w in cut)
        with torch.inference_mode():
            return torch.cat([self.model.get_audio_features(**i).pooler_output for i in inputs]).cpu().numpy()


@functools.cache
def clap(device=DEVICE):
    """`Clap` on `device`, loaded once."""
    return Clap(device)


def windows(wav, size, hop):
    """`wav` in windows of `size` samples, one each `hop`, zeros past its end,
    quantized to 16 bits toward zero, as LAION's own example feeds the model
    (https://github.com/LAION-AI/CLAP/blob/main/README.md, "quantize before send
    it in to the model")."""
    wav = (np.clip(wav, -1, 1) * INT16_MAX).astype(np.int16) / np.float32(INT16_MAX)
    # padded once, before it is cut, so a window is a view and not a copy
    padded = np.pad(wav, (0, size))
    return [padded[i : i + size] for i in range(0, len(wav), hop)]


def channels(x):
    """`(left, right)` of a frames × channels take; a mono take is both."""
    return (x, x) if x.ndim == 1 else (x[:, 0], x[:, 1])


def mono(x):
    left, right = channels(x)
    return (left + right) / 2


def mono_lufs(x, sr):
    """The integrated loudness of the mono the embedding hears."""
    return pyloudnorm.Meter(sr).integrated_loudness(mono(x).astype(np.float64))


def embedded(model, x, sr):
    """`model`'s frames of `x`, a mono signal at `sr`."""
    wav = torchaudio.transforms.Resample(sr, model.sr, **RESAMPLE)(torch.from_numpy(x.astype(np.float32))[None])[0]
    return model.frames(wav.numpy())


def heard(model, x, sr, lufs):
    """`model`'s frames of `x`, a take at `sr`, as its mono at `lufs`."""
    return embedded(model, mono(x).astype(np.float64) * 10 ** ((lufs - mono_lufs(x, sr)) / 20), sr)


def read(path):
    """The samples at `path`, frames by channels, and their rate."""
    return sf.read(path, dtype="float32")


def quietest(paths):
    """The integrated loudness of the quietest of `paths`, as `mono_lufs`
    measures it."""
    return min(mono_lufs(*read(p)) for p in paths)


def against(frames):
    """The Fréchet distance of a take's frames from `frames`, a function of
    the take's: fadtk's `score_individual` quantity, by TorchMetrics, which
    sums both sides' statistics in float64
    (https://github.com/Lightning-AI/torchmetrics/blob/v1.9.0/src/torchmetrics/image/fid.py#L376-L396)."""
    # a frame is a feature vector already, so nothing extracts one, and the
    # size gives its length
    # (https://lightning.ai/docs/torchmetrics/v1.9.0/image/frechet_inception_distance.html,
    # `input_img_size`)
    fid = FrechetInceptionDistance(torch.nn.Identity(), reset_real_features=False, input_img_size=frames.shape[1:])
    fid.update(torch.from_numpy(frames), real=True)

    def distance(taken):
        fid.reset()
        fid.update(torch.from_numpy(taken), real=False)
        return float(fid.compute())

    return distance


def corpus_frames(model, tracks, lufs):
    """The frames of a corpus's `tracks`, each a path and its sha256, heard at
    `lufs`, but for the `HOLDOUT` of the lowest sha256s, a choice no manifest
    order moves; and each of those held-out tracks' distance from them, by
    file name."""
    held = {sha for _, sha in sorted(tracks, key=lambda t: t[1])[:HOLDOUT]}
    frames = np.concatenate([heard(model, *read(path), lufs) for path, sha in tracks if sha not in held])
    distance = against(frames)
    calibration = {path.name: distance(heard(model, *read(path), lufs)) for path, sha in tracks if sha in held}
    return frames, dict(sorted(calibration.items()))
