"""How the judge hears audio and how far apart it hears two: a file's samples,
their mono at a level, resampled as fadtk does, through fadtk's LAION-CLAP
music embedding, and the Fréchet distance between frame statistics. A take, a
reference and a stem are heard alike, so every cache built from what it hears
(a corpus's statistics, a take's or a stem's frames) is keyed by `DIGEST`,
beside the system and packages that compute them (`record.environment`)."""

import functools
import sys
from pathlib import Path

import fadtk.model_loader
import numpy as np
import pyloudnorm
import soundfile as sf
import torch
import torchaudio
from fadtk.fad import calc_embd_statistics, calc_frechet_distance
from huggingface_hub import hf_hub_download

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "judge"))
from record import identity, written

# the checkpoint at the revision this judge was ratified on; the weights'
# licence is CC0 1.0 (its Hugging Face card at this revision)
LAION_CLAP = (
    "lukewys/laion_clap",
    "b3708341862f581175dba5c356a4ebf74a9b6651",
    "music_audioset_epoch_15_esc_90.14.pt",
)

# fadtk's LAION-CLAP music embedding ("L-CLAP mus"): "CLAP and L-CLAP
# outperform other embeddings for AQ and MQ MOS prediction" (§4.4 of
# https://arxiv.org/abs/2311.01616)
EMBEDDING = "music"
# Apple's GPU, the owner's Mac's, so a take embeds in a fraction of the CPU's
# time (the commit that set it records both)
DEVICE = "mps"
# fadtk's own resampler to a model's rate, `load_audio` in its fad.py
RESAMPLE = {
    "lowpass_filter_width": 64,
    "rolloff": 0.9475937167399596,
    "resampling_method": "sinc_interp_kaiser",
    "beta": 14.769656459379492,
}

# reference tracks left out of a corpus's statistics, so their own per-song
# FAD shows what real lofi scores (the controller's proposal)
HOLDOUT = 12

# these bytes decide a frame, and what is built from frames, as much as the
# audio does
DIGEST = identity((Path(__file__),))


class Clap(fadtk.model_loader.CLAPLaionModel):
    """fadtk's model on `device`. fadtk takes CUDA or else the CPU, and brings
    frames back from CUDA alone
    (https://github.com/microsoft/fadtk/blob/6f815282007288a7165d037a95dacd6d783b6f32/fadtk/model_loader.py#L38-L43)."""

    def __init__(self, device):
        super().__init__(EMBEDDING)
        self.device = torch.device(device)

    def _get_embedding(self, audio):
        return super()._get_embedding(audio).cpu()


@functools.cache
def clap(device=DEVICE):
    """fadtk's LAION-CLAP music model, at the pinned checkpoint, loaded once a
    `device`."""
    # fadtk loads whatever sits at its checkpoint path and downloads a missing
    # one from the repo's head
    # (https://github.com/microsoft/fadtk/blob/6f815282007288a7165d037a95dacd6d783b6f32/fadtk/model_loader.py#L303-L310),
    # so only a link to the pinned one may sit there
    repo, rev, file = LAION_CLAP
    seeded(Path(hf_hub_download(repo, file, revision=rev)), Path(fadtk.model_loader.__file__).parent / ".model-checkpoints" / file)
    model = Clap(device)
    model.load_model()
    return model


def seeded(pinned, at):
    """Links `at` to `pinned` unless it is already, `written` over whatever
    sits there, so judges seeding one venv at once each leave it whole."""
    if at.is_symlink() and at.resolve() == pinned.resolve():
        return
    at.parent.mkdir(parents=True, exist_ok=True)

    def link(partial):
        # a link a killed judge of this pid left
        partial.unlink(missing_ok=True)
        partial.symlink_to(pinned)

    written(at, link)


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
    return model.get_embedding(wav.numpy())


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


def frame_statistics(frames):
    """`frames`' mean and covariance, in float64. fadtk's mean stays in the
    float16 it rounds frames to
    (https://github.com/microsoft/fadtk/blob/6f815282007288a7165d037a95dacd6d783b6f32/fadtk/model_loader.py#L46-L48,
    fad.py#L48 beside it), so its part of a take's distance, between 0.25 and
    0.5, moves in steps of 2.4e-4, and a hair between two devices' frames can
    move it a whole one. pytorch-fid and
    TorchMetrics take both in float64
    (https://github.com/mseitzer/pytorch-fid/blob/b9c18118d082cbd263c1b8963fc4221dc1cbb659/src/pytorch_fid/fid_score.py#L155,
    https://github.com/Lightning-AI/torchmetrics/blob/1802f1d2798181cb3deca1fb9c406e0c1dcd4b52/src/torchmetrics/image/fid.py#L396)."""
    return calc_embd_statistics(frames.astype(np.float64))


def distance(stats, frames):
    """The Fréchet distance from `stats`, a mean and a covariance, to
    `frames`' `frame_statistics`: fadtk's `score_individual` quantity, but for
    its mean's precision."""
    return float(calc_frechet_distance(*stats, *frame_statistics(frames)))


def corpus_statistics(model, tracks, lufs):
    """The frame statistics of a corpus's `tracks`, each a path and its
    sha256, heard at `lufs`, but for the `HOLDOUT` of the lowest sha256s, a
    choice no manifest order moves; and each of those held-out tracks'
    distance from them, by file name."""
    held = {sha for _, sha in sorted(tracks, key=lambda t: t[1])[:HOLDOUT]}
    frames = np.concatenate([heard(model, *read(path), lufs) for path, sha in tracks if sha not in held])
    stats = frame_statistics(frames)
    calibration = {path.name: distance(stats, heard(model, *read(path), lufs)) for path, sha in tracks if sha in held}
    return stats, dict(sorted(calibration.items()))
