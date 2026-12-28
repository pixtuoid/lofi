"""Where a time falls on a track's beat grid, in the standard library alone so
`test_grid.py` runs it without the analysis's venv."""

from bisect import bisect_right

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


def whole_bars(beats, downbeats):
    """The first beat of each whole bar of `beats`, by its index as `downbeats`
    are, counted afresh from each of those, as Beat This! numbers its own beats
    (https://github.com/CPJKU/beat_this/blob/v1.1.0/beat_this/utils.py#L26-L76):
    a beat the reader misses or hears twice, or a downbeat it hears inside a bar,
    costs that bar, where counted on from the first downbeat it would turn every
    bar after it."""
    ends = [*downbeats, len(beats) - 1]
    return [first for start, end in zip(ends, ends[1:]) for first in range(start, end - BEATS_PER_BAR + 1, BEATS_PER_BAR)]


def in_whole_bars(notes, beats, bars):
    """Each of `notes`, rows led by their start, that `placed` puts in one of
    the whole `bars` of `beats`, paired with what it gives, its 16th counted from
    the bar's downbeat. A bar cut short holds notes but counts as no bar."""
    held = []
    for note in notes:
        if where := placed(note[0], beats):
            step, *rest = where
            bar = bisect_right(bars, step // STEPS_PER_BEAT) - 1
            if bar >= 0 and (step := step - bars[bar] * STEPS_PER_BEAT) < STEPS:
                held.append((note, (step, *rest)))
    return held


def share(held):
    """The share of `held` that holds, None of none."""
    held = list(held)
    return round(sum(held) / len(held), 3) if held else None


def placement(notes, beats, bars):
    """Where `notes` fall over the whole `bars` of `beats`: the notes a bar, each
    16th's, and the shares on a beat and on an off-eighth."""
    steps = [step for _, (step, _, _) in in_whole_bars(notes, beats, bars)]
    return {
        "notes_per_bar": round(len(steps) / len(bars), 2),
        "steps": [round(steps.count(step) / len(bars), 3) for step in range(STEPS)],
        "on_beat_share": share(step % STEPS_PER_BEAT == 0 for step in steps),
        "off_eighth_share": share(step % STEPS_PER_BEAT == STEPS_PER_BEAT // 2 for step in steps),
    }


def with_kick(notes, beats, bars, kicks):
    """The share of `notes` in the whole `bars` of `beats` with one of `kicks`,
    nearer it than half a 16th: a bass speaks later than the kick it is struck
    with."""
    return share(any(abs(k - note[0]) < span / STEPS_PER_BEAT / 2 for k in kicks) for note, (_, _, span) in in_whole_bars(notes, beats, bars))
