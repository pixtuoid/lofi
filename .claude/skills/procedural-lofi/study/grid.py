"""Where a time falls on a track's beat grid, how alike its bars are, and
what a track without a kit has no grid for, in the standard library alone so
`test_grid.py` runs it without the analysis's venv."""

from bisect import bisect_right

BEATS_PER_BAR = 4
STEPS_PER_BEAT = 4
STEPS = BEATS_PER_BAR * STEPS_PER_BEAT


def placed(t, beats):
    """Where `t` falls on the grid `beats` lays from a downbeat: its 16th from
    that downbeat, its phase in its beat and that beat's length; None off the
    grid."""
    at = bisect_right(beats, t) - 1
    if at < 0 or at + 1 >= len(beats):
        return None
    span = beats[at + 1] - beats[at]
    phase = (t - beats[at]) / span
    return at * STEPS_PER_BEAT + int(round(phase * STEPS_PER_BEAT)), phase, span


def on_grid(starts, beats):
    """Each of `starts` that falls on the grid `beats` lays, with where."""
    return [(t, where) for t in starts if (where := placed(t, beats))]


def share(held):
    """The share of `held` that holds, None of none."""
    held = list(held)
    return round(sum(held) / len(held), 3) if held else None


def placement(starts, beats, n_bars):
    """Where `starts` fall on the grid `beats` lays: each 16th's onsets a bar
    over `n_bars`, and the shares on a beat and on an off-eighth."""
    steps = [step % STEPS for _, (step, _, _) in on_grid(starts, beats)]
    return {
        "steps": [round(steps.count(step) / max(n_bars, 1), 3) for step in range(STEPS)],
        "on_beat_share": share(step % STEPS_PER_BEAT == 0 for step in steps),
        "off_eighth_share": share(step % STEPS_PER_BEAT == STEPS_PER_BEAT // 2 for step in steps),
    }


def with_kick(starts, beats, kicks):
    """The share of `starts` on the grid `beats` lays with one of `kicks`,
    nearer it than half a 16th: a bass speaks later than the kick it is struck
    with."""
    return share(any(abs(k - t) < span / STEPS_PER_BEAT / 2 for k in kicks) for t, (_, _, span) in on_grid(starts, beats))


def likeness(line, lag):
    """How alike each bar of `line`, `(16th from the first downbeat, pitch)`
    onsets, is to the bar `lag` before it: the share of the onsets either
    holds that both do, one a bar with a bar `lag` before it."""
    by_bar = {}
    for step, pitch in line:
        by_bar.setdefault(step // STEPS, set()).add((step % STEPS, pitch))
    return [
        len(by_bar[bar] & by_bar[bar - lag]) / len(by_bar[bar] | by_bar[bar - lag])
        for bar in by_bar
        if bar - lag in by_bar
    ]


# a drums stem under this share of the mix's power holds the separation's
# residue, no kit: it sits between the kitless playlists' highest share and the
# kit ones' lowest, as the commit that set it records
MIN_KIT_SHARE = 0.01
# what each part keeps without a grid, which its tracker's grid only segments:
# where its notes sit and how they move, a chord's quality and root; never a
# count a bar, a place on the grid or a drum hit
UNGRIDDED_BASS = ("register", "legato", "median_note_ms")
UNGRIDDED_MELODY = ("register", "interval_hist", "pentatonic_share", "step_share")
UNGRIDDED_HARMONY = ("qualities", "roots")


def has_kit(powers):
    """Whether a track's stems' `powers` hold a drum kit."""
    return powers["drums"] / sum(powers.values()) >= MIN_KIT_SHARE


def without_grid(row):
    """`row` with every count a bar, every place on the grid and every drum hit
    unset: a track without a kit has no beat grid, only the fixed one
    `analyze.py` segments what it keeps on."""
    def keep(part, fields):
        return part and {k: (v if k in fields else None) for k, v in part.items()}

    return {
        **row,
        **dict.fromkeys(("tempo", "beats", "downbeat", "four_four", "grid_from", "drums", "kick", "snare", "hat")),
        "harmony": keep(row["harmony"], UNGRIDDED_HARMONY),
        "bass": keep(row["bass"], UNGRIDDED_BASS),
        "melody": keep(row["melody"], UNGRIDDED_MELODY),
    }
