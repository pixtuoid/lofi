"""How `stems.py` splits a take into stems, in the standard library alone so
`scorecard.py` holds a style's targets to the split its takes get."""

# Rouard et al., ICASSP 2023; "achieves a SDR of 9.00 dB on the MUSDB HQ test
# set" (https://github.com/facebookresearch/demucs)
MODEL = "htdemucs_ft"
# apply_model offsets the mix by an unseeded random draw per shift and averages
# the shifts (demucs/apply.py, v4.0.1): one shift averages nothing, so it only
# made two splits of one take differ, and a card read the draw as the sound
SHIFTS = 0
OVERLAP = 0.25
# the image's packages and GPU make the stems too: deterministic kernels give
# the same stems only on one release and platform
# (https://pytorch.org/docs/2.0/notes/randomness.html)
PACKAGES = ["torch==2.0.1", "torchaudio==2.0.2", "demucs==4.0.1", "soundfile==0.12.1", "numpy<2"]
GPU = "T4"
# a stem directory's `done` and a style's targets record it: stems split
# another way are split again, and targets measured from them refuse a card.
# Lists, not tuples, so a record read back from JSON compares equal.
SPLIT = {"model": MODEL, "shifts": SHIFTS, "overlap": OVERLAP, "packages": PACKAGES, "gpu": GPU}
