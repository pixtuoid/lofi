//! What each lane plays, and the recipe `stream`'s chain for it reads.

use super::voices::{ChordTone, bass_note, chord, drum_hit};
use super::{NoteVoice, onset};
use crate::compose::{Chair, HeldChord, Hit, Kit, Lane, Note, Score};
use crate::dsp::NoiseStream;

/// Every recipe a style's lanes sound with: the ONE authority the lane chains
/// read.
#[derive(Clone, Copy)]
pub(crate) struct Sound {
    /// The sounds the stream grades its note and hit lanes' corners and drives
    /// between, at no daylight and at full: itself at the end its songs start
    /// in, or its own corners and drives are never heard.
    pub(crate) grade_ends: [&'static Sound; 2],
    pub(crate) pad: PadTone,
    pub(crate) chord: ChordTone,
    pub(crate) sparkle: Recipe,
    pub(crate) comp: Recipe,
    pub(crate) bass: Recipe,
    /// Its gains bring the kit toward the scorecard's `drums %` of the style's
    /// playlist.
    pub(crate) drums: Recipe,
    /// The peak of the median pop of the texture's crackle, in dB re full scale
    /// ahead of the lane's tilt and the mix's gains, set for a take's pops to
    /// peak as far under its loudness as its playlist's ticks do under their
    /// track's (LOFI-BIBLE.md §3, Texture).
    pub(crate) pop_peak_db: f64,
    /// How much every lane's gain in the mix is raised, in dB, at each of
    /// [`TIER_INTENSITIES`](crate::stream::master::TIER_INTENSITIES), which puts
    /// the style's median song at
    /// [`ROOM_LUFS`](crate::stream::master::ROOM_LUFS) in each dry room.
    /// `lofi_measure --pins` prints the levels that do.
    pub(crate) level_db: [f64; 3],
}

/// A pad's tone before the tape (a low-pass, then a slow swell) and its levels,
/// around the tape and in the mix.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PadTone {
    pub(crate) cutoff_hz: f32,
    pub(crate) swell_hz: f32,
    pub(crate) swell_depth: f32,
    pub(crate) gains: Gains,
    /// Its gain, ahead of the style's `level_db`, at each of
    /// [`TIER_INTENSITIES`](crate::stream::master::TIER_INTENSITIES): the bed
    /// of an empty room, and under the beat in the others.
    pub(crate) tier_gains: [f32; 3],
}

impl PadTone {
    /// The swell's gain at its phase in radians: the caller keeps the clock,
    /// since a song's outruns f32.
    pub(crate) fn swell(self, phase: f32) -> f32 {
        1.0 + self.swell_depth * phase.sin()
    }
}

/// The tape drive of the pad, and of every lane whose [`Recipe`] keeps it.
pub(crate) const DRIVE: f32 = 1.6;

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

/// What one lane of a score plays: the ONE mapping from a lane to its events
/// and voice, each lane in the `sound` of its song's style.
pub(crate) enum Part<'a> {
    /// Chords, each held its length and its ring.
    Chords {
        chords: &'a [HeldChord],
        sound: &'static Sound,
    },
    /// Notes, played through `voice` as `recipe` reads a style's sound,
    /// whose corner and drive the stream grades between the sound's `grade_ends`.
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
    /// The texture's vinyl crackle: no notes, and one sound in every style, at
    /// its style's [`pop_peak_db`](Sound::pop_peak_db).
    Crackle { pop_peak_db: f64 },
}

/// What `lane` of `score` plays in a bar its form puts in `chair`.
pub(crate) fn part(score: &Score, lane: Lane, chair: Chair) -> Part<'_> {
    let sound = &score.style.sound;
    match lane {
        Lane::Pad => Part::Chords {
            chords: &score.chords,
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
        Lane::Texture => Part::Crackle {
            pop_peak_db: sound.pop_peak_db,
        },
    }
}

impl Part<'_> {
    /// Each note's first sample in the loop at `sr`, in event order.
    pub(crate) fn onsets(&self, sr: u32) -> Vec<usize> {
        match *self {
            Part::Chords { chords, .. } => chords.iter().map(|c| onset(c.at, sr)).collect(),
            Part::Notes { events, .. } => events.iter().map(|n| onset(n.at, sr)).collect(),
            Part::Hits { hits, .. } => hits.iter().map(|h| onset(h.at, sr)).collect(),
            Part::Crackle { .. } => Vec::new(),
        }
    }

    /// Note `i` of [`onsets`](Self::onsets) at `sr`, and the gain it mixes in
    /// at; a hit draws its noise from `rng`.
    pub(crate) fn note(&self, i: usize, rng: &mut NoiseStream, sr: u32) -> (Vec<f32>, f32) {
        match *self {
            Part::Chords { chords, sound } => {
                let c = &chords[i];
                (chord(sound.chord, &c.notes, c.dur, sr), 1.0)
            }
            Part::Notes { events, voice, .. } => {
                let n = events[i];
                (voice(n.midi, n.dur, n.vel, sr), 1.0)
            }
            Part::Hits { hits, kit, .. } => {
                let h = hits[i];
                (drum_hit(rng, h.kind, &kit, sr), h.gain)
            }
            Part::Crackle { .. } => (Vec::new(), 1.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compose::song::tests::test_score;

    /// The lead plays each note on its song's instrument, whichever of its
    /// style's that is and whichever chair the bar is in; the comp, in each
    /// chair, that chair's notes on its instrument.
    #[test]
    fn a_part_plays_its_songs_instrument() {
        use crate::compose::Instrument;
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
            for &(instrument, _) in style.playing.lead.instruments {
                let score = Score {
                    lead_instrument: instrument,
                    ..test_score(style)
                };
                let lane = Lane::Sparkle;
                for chair in Chair::ALL {
                    assert!(
                        plays(&score, lane, chair, instrument),
                        "{style:?}'s {lane:?} in {chair:?} left its {instrument:?}"
                    );
                }
            }
            let comps: Vec<_> = (style.playing.every_comp())
                .map(|part| part.instrument)
                .collect();
            for (&first, &second) in comps.iter().zip(comps.iter().cycle().skip(1)) {
                let mut score = test_score(style);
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
        use crate::style::STYLES;
        for style in STYLES {
            let score = test_score(style);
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
                    (Part::Chords { sound, .. }, Part::Chords { sound: its, .. }) => {
                        std::ptr::eq(*sound, *its)
                    }
                    (Part::Crackle { pop_peak_db }, Part::Crackle { pop_peak_db: its }) => {
                        pop_peak_db == its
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

    /// Each hit plays on its song's kit, not the voices' own.
    #[test]
    fn a_hit_plays_its_songs_kit() {
        use crate::dsp::SAMPLE_RATE;
        let score = test_score(&crate::style::HIPHOP);
        assert_ne!(
            score.kit,
            Kit::UNIT,
            "the test song plays the voices' own kit"
        );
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
