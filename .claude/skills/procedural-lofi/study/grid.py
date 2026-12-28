"""Where a time falls on a track's beat grid, in the standard library alone so
`test_grid.py` runs it without the analysis's venv."""

from bisect import bisect_right
from collections import Counter

BEATS_PER_BAR = 4
STEPS_PER_BEAT = 4
STEPS = BEATS_PER_BAR * STEPS_PER_BEAT


def placed(t, beats):
    """Where `t` falls on the grid `beats` lays: its 16th from the first of them,
    its phase in its beat and that beat's length; None off the grid."""
    at = bisect_right(beats, t) - 1
    if at < 0 or at + 1 >= len(beats):
        return None
    span = beats[at + 1] - beats[at]
    phase = (t - beats[at]) / span
    return at * STEPS_PER_BEAT + int(round(phase * STEPS_PER_BEAT)), phase, span


def on_grid(notes, beats):
    """Each of `notes`, rows led by their start, on the grid `beats` lays, paired
    with where `placed` puts it."""
    return [(note, where) for note in notes if (where := placed(note[0], beats))]


def whole_bars(beats, downbeats):
    """The first beat of each whole bar of `beats`, by its index as `downbeats`
    are, counted afresh from each of those, as Beat This! numbers its own beats
    (https://github.com/CPJKU/beat_this/blob/v1.1.0/beat_this/utils.py#L26-L76):
    counted on from the first, a beat missed or heard twice would turn every bar
    after it. Between two downbeats no whole number of bars apart, a beat is
    missed or heard twice or a downbeat is heard where none is, and nothing says
    which, so none there is whole."""
    last = len(beats) - 1
    ends = [*downbeats, last - (last - downbeats[-1]) % BEATS_PER_BAR]
    return [
        first
        for start, end in zip(ends, ends[1:])
        if (end - start) % BEATS_PER_BAR == 0
        for first in range(start, end, BEATS_PER_BAR)
    ]


def by_step(notes, beats, bars):
    """How many of `notes` each 16th of a bar holds, over the whole `bars` of
    `beats`; none where no bar is whole."""
    held = Counter(step for _, (step, _, _) in on_grid(notes, beats))
    return [round(sum(held[first * STEPS_PER_BEAT + step] for first in bars) / len(bars), 3) for step in range(STEPS)] if bars else []


def share(held):
    """The share of `held` that holds, None of none."""
    held = list(held)
    return round(sum(held) / len(held), 3) if held else None


def placement(notes, beats):
    """Where `notes` fall on the grid `beats` lays, whichever of them start a
    bar: the notes a bar, and the shares on a beat and on an off-eighth."""
    steps = [step for _, (step, _, _) in on_grid(notes, beats)]
    return {
        "notes_per_bar": round(len(steps) * BEATS_PER_BAR / (len(beats) - 1), 2),
        "on_beat_share": share(step % STEPS_PER_BEAT == 0 for step in steps),
        "off_eighth_share": share(step % STEPS_PER_BEAT == STEPS_PER_BEAT // 2 for step in steps),
    }


def with_kick(notes, beats, kicks):
    """The share of `notes` on the grid `beats` lays with one of `kicks`, nearer
    it than half a 16th: a bass speaks later than the kick it is struck with."""
    return share(any(abs(k - note[0]) < span / STEPS_PER_BEAT / 2 for k in kicks) for note, (_, _, span) in on_grid(notes, beats))
