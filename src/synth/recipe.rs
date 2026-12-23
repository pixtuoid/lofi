//! The lane recipe both chains read.

use super::voices::{ChordTone, bass_note, chord, drum_hit};
use super::{NoteVoice, SR, bar_onset, onset};
use crate::compose::{Chair, Hit, Kit, Lane, Note, Score, kicks};
use crate::dsp::NoiseStream;

/// Every recipe a style's lanes sound with: the ONE authority
/// [`render_lane`](super::render_lane) and the lane chains read.
pub(crate) struct Sound {
    pub(crate) pad: PadTone,
    pub(crate) chord: ChordTone,
    pub(crate) sparkle: Recipe,
    pub(crate) comp: Recipe,
    pub(crate) bass: Recipe,
    /// Its gains bring the kit toward LOFI-BIBLE.md §3's stem share, as far as
    /// a take at [`TARGET_LUFS`](crate::audition::TARGET_LUFS) keeps from
    /// clipping.
    pub(crate) drums: Recipe,
    pub(crate) bed: Bed,
}

/// A generated pad's tone before the tape: a low-pass, then a slow swell.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PadTone {
    pub(crate) cutoff_hz: f32,
    pub(crate) swell_hz: f32,
    pub(crate) swell_depth: f32,
    pub(crate) gains: Gains,
}

impl PadTone {
    /// The swell's gain at its phase in radians: the caller keeps the clock,
    /// since [`bed_swell`](Self::bed_swell)'s f32 clock is ratified and a
    /// song's outruns f32.
    pub(crate) fn swell(self, phase: f32) -> f32 {
        1.0 + self.swell_depth * phase.sin()
    }

    /// The swell's gain on sample `i` of a whole-lane pad.
    pub(super) fn bed_swell(self, i: usize) -> f32 {
        self.swell(std::f32::consts::TAU * self.swell_hz * i as f32 / SR)
    }
}

/// A note or a hit lane's recipe: its low-pass corner, the tape's drive and
/// its gains.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Recipe {
    pub(crate) cutoff_hz: f32,
    pub(crate) drive: f32,
    pub(crate) gains: Gains,
}

/// A lane's gains around its tape, which set how loud each of its notes
/// sounds, as a sampler's volume does under its velocities
/// (<https://sfzformat.com/opcodes/volume/>). They are given, never read off
/// what the lane plays: a level that follows a part's peak or loudness turns
/// one written softer, thinner or sparser back up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Gains {
    /// Into the tape, where it and the drive both set the lane's tone and its
    /// level.
    pub(crate) into_tape: f64,
    /// Out of it, which moves the level alone.
    pub(crate) out: f64,
}

/// How a style's texture bed runs against its groove.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Bed {
    /// On a length of its own, out of phase with the groove.
    Free,
    /// A loop long, ducking under every kick its groove lays, so the room
    /// breathes with it.
    Breathing,
}

/// What one lane of a score plays: the ONE mapping from a lane to its events
/// and voice, read by [`render_lane`](super::render_lane) and by the stream
/// alike, each lane in the `sound` of its song's style.
pub(crate) enum Part<'a> {
    /// A chord a bar, each held through the bar and its ring.
    Chords {
        chords: &'a [[u8; 4]],
        bar_s: f32,
        sound: &'static Sound,
    },
    /// Notes, played through `voice` as `recipe` reads a style's sound,
    /// whose corner and drive the stream grades between styles.
    Notes {
        events: &'a [Note],
        voice: NoteVoice,
        recipe: fn(&Sound) -> Recipe,
        sound: &'static Sound,
    },
    /// Drum hits, played as `recipe` reads a style's sound.
    Hits {
        hits: &'a [Hit],
        kit: Kit,
        recipe: fn(&Sound) -> Recipe,
        sound: &'static Sound,
    },
    /// The texture: a bed with no notes, which [`Part::ducks`] under the
    /// kicks of `hits`.
    Bed {
        sound: &'static Sound,
        hits: &'a [Hit],
    },
}

/// What `lane` of `score` plays in a bar its form puts in `chair`.
pub(crate) fn part(score: &Score, lane: Lane, chair: Chair) -> Part<'_> {
    let sound = &score.style.sound;
    match lane {
        Lane::Pad => Part::Chords {
            chords: &score.bar_chords,
            bar_s: score.bar_s(),
            sound,
        },
        Lane::Sparkle => Part::Notes {
            events: &score.sparkle,
            voice: score.lead_instrument.voice(),
            recipe: |sound| sound.sparkle,
            sound,
        },
        Lane::Comp => Part::Notes {
            events: &score.comps[chair as usize].notes,
            voice: score.comps[chair as usize].instrument.voice(),
            recipe: |sound| sound.comp,
            sound,
        },
        Lane::Bass => Part::Notes {
            events: &score.bass,
            voice: bass_note,
            recipe: |sound| sound.bass,
            sound,
        },
        Lane::Drums => Part::Hits {
            hits: &score.drums,
            kit: score.kit,
            recipe: |sound| sound.drums,
            sound,
        },
        Lane::Texture => Part::Bed {
            sound,
            hits: &score.drums,
        },
    }
}

impl Part<'_> {
    /// Each note's first sample in the loop at `sr`, in event order: where
    /// [`render_lane`](super::render_lane) places it at
    /// [`SAMPLE_RATE`](crate::dsp::SAMPLE_RATE).
    pub(crate) fn onsets(&self, sr: u32) -> Vec<usize> {
        match *self {
            Part::Chords { chords, bar_s, .. } => (0..chords.len())
                .map(|bar| bar_onset(bar, bar_s, sr))
                .collect(),
            Part::Notes { events, .. } => events.iter().map(|n| onset(n.at, sr)).collect(),
            Part::Hits { hits, .. } => hits.iter().map(|h| onset(h.at, sr)).collect(),
            Part::Bed { .. } => Vec::new(),
        }
    }

    /// The times in the loop a bed ducks under, in order: a
    /// [`Bed::Breathing`] bed's kicks. The other lanes' sidechain is
    /// `whole::sidechained`'s.
    pub(crate) fn ducks(&self) -> Vec<f32> {
        match *self {
            Part::Bed { sound, hits } if sound.bed == Bed::Breathing => kicks(hits),
            _ => Vec::new(),
        }
    }

    /// Note `i` of [`onsets`](Self::onsets) at `sr`, and the gain it mixes in
    /// at; a hit draws its noise from `rng`.
    pub(crate) fn note(&self, i: usize, rng: &mut NoiseStream, sr: u32) -> (Vec<f32>, f32) {
        match *self {
            Part::Chords {
                chords,
                bar_s,
                sound,
            } => (chord(sound.chord, &chords[i], bar_s, sr), 1.0),
            Part::Notes { events, voice, .. } => {
                let n = events[i];
                (voice(n.midi, n.dur, n.vel, sr), 1.0)
            }
            Part::Hits { hits, kit, .. } => {
                let h = hits[i];
                (drum_hit(rng, h.kind, &kit, sr), h.gain)
            }
            Part::Bed { .. } => (Vec::new(), 1.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A free bed loops on its own length, out of phase with the groove, so
    /// only a breathing bed, a loop long, ducks: under every kick it lays.
    #[test]
    fn only_a_breathing_bed_ducks_and_under_every_kick() {
        for style in crate::style::STYLES {
            for seed in 0..8 {
                let score = crate::compose::compose(style, seed);
                let ducks = part(&score, Lane::Texture, Chair::First).ducks();
                match style.sound.bed {
                    Bed::Free => assert!(ducks.is_empty(), "{style:?} seed {seed}"),
                    Bed::Breathing => {
                        let mut kicks: Vec<f32> = score.kicks().collect();
                        kicks.sort_by(f32::total_cmp);
                        assert!(!kicks.is_empty());
                        assert_eq!(ducks, kicks, "{style:?} seed {seed}");
                    }
                }
            }
        }
    }

    /// The lead plays each note on the instrument its song drew, whichever its
    /// pool holds and whichever chair the bar is in; the comp, in each chair,
    /// that chair's notes on its instrument.
    #[test]
    fn a_part_plays_its_songs_instrument() {
        use crate::compose::{Instrument, compose};
        use crate::dsp::SAMPLE_RATE;
        let plays = |score: &Score, lane, chair, instrument: Instrument| {
            let part = part(score, lane, chair);
            let Part::Notes { events, .. } = part else {
                panic!("{lane:?} plays notes");
            };
            let n = events.first().expect("the song plays its part");
            let (played, _) = part.note(0, &mut NoiseStream::new(0), SAMPLE_RATE);
            played == instrument.voice()(n.midi, n.dur, n.vel, SAMPLE_RATE)
        };
        for style in crate::style::STYLES {
            for &(instrument, _) in style.writing.lead.instruments {
                let score = Score {
                    lead_instrument: instrument,
                    ..compose(style, 0)
                };
                let lane = Lane::Sparkle;
                for chair in Chair::ALL {
                    assert!(
                        plays(&score, lane, chair, instrument),
                        "{style:?}'s {lane:?} in {chair:?} left its {instrument:?}"
                    );
                }
            }
            let pool: Vec<_> = style.writing.comp_instruments().collect();
            for (&(first, _), &(second, _)) in pool.iter().zip(pool.iter().cycle().skip(1)) {
                let mut score = compose(style, 0);
                for (comp, instrument) in score.comps.iter_mut().zip([first, second]) {
                    comp.instrument = instrument;
                }
                let lane = Lane::Comp;
                for (chair, instrument) in Chair::ALL.into_iter().zip([first, second]) {
                    assert!(
                        plays(&score, lane, chair, instrument),
                        "{style:?}'s {lane:?} in {chair:?} left its {instrument:?}"
                    );
                    let Part::Notes { events, .. } = part(&score, lane, chair) else {
                        panic!("{lane:?} plays notes");
                    };
                    assert!(
                        std::ptr::eq(events, score.comps[chair as usize].notes.as_slice()),
                        "{style:?}'s {lane:?} in {chair:?} plays another chair's notes"
                    );
                }
            }
        }
    }

    /// The stream builds each lane's chain from its first chair's part, so
    /// both chairs of a lane read one recipe and one sound: a recipe a
    /// chair's instrument moved would play through the first's chain.
    #[test]
    fn both_chairs_of_a_lane_read_one_recipe() {
        use crate::compose::compose;
        use crate::style::STYLES;
        for style in STYLES {
            let score = compose(style, 0);
            for lane in Lane::ALL {
                let [first, second] = Chair::ALL.map(|chair| part(&score, lane, chair));
                let one = match (&first, &second) {
                    (
                        Part::Notes { recipe, sound, .. },
                        Part::Notes {
                            recipe: other,
                            sound: its,
                            ..
                        },
                    ) => {
                        std::ptr::eq(*sound, *its)
                            && STYLES.iter().all(|s| recipe(&s.sound) == other(&s.sound))
                    }
                    (
                        Part::Hits { recipe, sound, .. },
                        Part::Hits {
                            recipe: other,
                            sound: its,
                            ..
                        },
                    ) => {
                        std::ptr::eq(*sound, *its)
                            && STYLES.iter().all(|s| recipe(&s.sound) == other(&s.sound))
                    }
                    (Part::Chords { sound, .. }, Part::Chords { sound: its, .. })
                    | (Part::Bed { sound, .. }, Part::Bed { sound: its, .. }) => {
                        std::ptr::eq(*sound, *its)
                    }
                    _ => false,
                };
                assert!(
                    one,
                    "{style:?}'s {lane:?} reads another recipe in its second chair"
                );
            }
        }
    }

    /// The stream plays each hit with its song's kit, not the voices' own.
    #[test]
    fn a_streamed_hit_plays_its_songs_kit() {
        use crate::dsp::SAMPLE_RATE;
        let score = crate::compose::compose(&crate::style::HIPHOP, 0);
        assert_ne!(score.kit, Kit::UNIT, "seed 0 draws the voices' own kit");
        let drums = part(&score, Lane::Drums, Chair::First);
        for (i, h) in score.drums.iter().enumerate() {
            let hit = |kit| drum_hit(&mut NoiseStream::new(5), h.kind, kit, SAMPLE_RATE);
            let (played, _) = drums.note(i, &mut NoiseStream::new(5), SAMPLE_RATE);
            assert!(played == hit(&score.kit), "hit {i} left its song's kit");
            assert!(
                played != hit(&Kit::UNIT),
                "hit {i} plays the voices' own kit"
            );
        }
    }
}
