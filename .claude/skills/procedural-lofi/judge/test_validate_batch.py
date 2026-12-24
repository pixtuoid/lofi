#!/usr/bin/env python3
"""The batch validator's tests: `python3 -I test_validate_batch.py`, with no venv."""

import sys
import tempfile
import unittest
import wave
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))
from validate_batch import Invalid, Takes, replaced, validate

# the takes `Batches` writes on both sides, a written song's and a seed's
PAIRS = ["gen_hiphop_empty_hiphop_take-2-bows.wav", "gen_sleep_busy_sleep_003.wav"]


def write_wav(path, frames=8):
    with wave.open(str(path), "wb") as w:
        w.setnchannels(2)
        w.setsampwidth(2)
        w.setframerate(44100)
        w.writeframes(b"\0" * (frames * 4))


class Batches(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)
        for side in ("base", "cand"):
            (self.dir / side).mkdir()
            (self.dir / side / "COMMIT").write_text(side[0] * 40 + "\n")
            for name in PAIRS:
                write_wav(self.dir / side / name)

    def tearDown(self):
        self.tmp.cleanup()

    def assertInvalid(self, why):
        """The batch is refused with a message holding `why`."""
        with self.assertRaises(Invalid) as caught:
            validate(self.dir)
        self.assertIn(why, str(caught.exception))

    def test_a_batch_of_named_pairs_is_valid_and_its_commits_are_no_take(self):
        self.assertEqual(validate(self.dir), Takes(PAIRS, [], [], []))

    def test_a_pair_whose_sides_differ_is_told_from_an_identical_one(self):
        write_wav(self.dir / "cand" / PAIRS[1], frames=9)
        self.assertEqual(validate(self.dir).differ, [PAIRS[1]])

    def test_any_subset_of_takes_is_valid(self):
        for side in ("base", "cand"):
            (self.dir / side / PAIRS[1]).unlink()
        self.assertEqual(validate(self.dir).paired, PAIRS[:1])

    def test_no_pair_is_invalid(self):
        for side in ("base", "cand"):
            for p in (self.dir / side).glob("*.wav"):
                p.unlink()
        self.assertInvalid("no take on both sides")

    def test_a_take_on_one_side_only_is_listed_new_or_gone(self):
        (self.dir / "cand" / PAIRS[1]).unlink()
        write_wav(self.dir / "cand" / "gen_dusk_moderate_hiphop_000.wav")
        self.assertEqual(validate(self.dir), Takes(PAIRS[:1], ["gen_dusk_moderate_hiphop_000.wav"], [PAIRS[1]], []))

    def test_a_batch_whose_takes_are_each_on_one_side_is_invalid(self):
        (self.dir / "cand" / PAIRS[1]).unlink()
        (self.dir / "base" / PAIRS[0]).unlink()
        self.assertInvalid("no take on both sides")

    def test_takes_are_replaced_where_each_side_holds_some_past_a_change_of_length(self):
        empty, busy, rain = "gen_hiphop_empty_hiphop", "gen_hiphop_busy_hiphop", "gen_rain_moderate_hiphop"
        dusk, quarter = "gen_dusk_moderate_hiphop", "gen_twilight_quarter_sleep"
        for new, gone, want in (
            ([empty, rain], [], False),
            ([], [empty, rain], False),
            # a pool's new weights lengthen one mix's run of seeds and shorten
            # another's, in one group or two
            ([empty], [rain], False),
            ([empty], [busy], False),
            ([empty], [empty], True),
            # nothing is left to pair a mix one side alone plays, so no run of
            # its seeds changed length
            ([dusk], [rain], False),
            ([], [quarter], False),
            ([dusk], [quarter], True),
        ):
            takes = Takes(
                [f"{mix}_000.wav" for mix in (empty, busy, rain)],
                [f"{mix}_001.wav" for mix in new],
                [f"{mix}_002.wav" for mix in gone],
                [],
            )
            self.assertEqual(replaced(takes), want, (new, gone))

    def test_a_name_lofi_audition_never_writes_is_invalid(self):
        for side in ("base", "cand"):
            write_wav(self.dir / side / "take_00.wav")
        self.assertInvalid("take_00.wav")

    def test_a_take_that_names_no_style_is_invalid(self):
        # the judge reads a take's corpus off its style
        write_wav(self.dir / "cand" / "gen_hiphop_empty_000.wav")
        self.assertInvalid("gen_hiphop_empty_000.wav is not a lofi_audition take")

    def test_a_missing_side_is_invalid(self):
        (self.dir / "cand").rename(self.dir / "elsewhere")
        self.assertInvalid("cand/ is not a directory")


if __name__ == "__main__":
    unittest.main()
