//! What each lane plays, and the recipe `stream`'s chain for it reads.

use super::voices::{BassVoice, ChordTone, chord, drum_hit, drum_lead_in_s};
use super::{NoteVoice, onset, samples_at};
use crate::compose::{Chair, HeldChord, Hit, Instrument, Kit, Lane, Note, Score};
use crate::dsp::{NoiseStream, gain_of_db};

/// Every recipe a style's lanes sound with: the ONE authority the lane chains
/// read.
#[derive(Clone, Copy)]
pub(crate) struct Sound {
    pub(crate) pad: PadTone,
    pub(crate) chord: ChordTone,
    pub(crate) sparkle: Recipe,
    pub(crate) comp: Recipe,
    pub(crate) bass_voice: BassVoice,
    pub(crate) bass: Recipe,
    /// Its gains bring the kit toward the scorecard's `drums %` of the style's
    /// playlist.
    pub(crate) drums: Recipe,
    /// The gain the lead's lane takes out of its tape for an instrument, in dB:
    /// none for one not named, since a voice's level is set for it to sound a line
    /// as loud as a style's other leads. A lane cut lower than the one a voice's
    /// level was set in can undo that.
    pub(crate) lead_gains_db: &'static [(Instrument, f64)],
    /// The lanes its songs' filter moves.
    pub(crate) filtered: &'static [Lane],
    /// How far its lanes dip under each kick.
    pub(crate) duck_db: Ducks,
    /// The level of its pad's, lead's and comp's side, in dB re their mid.
    pub(crate) melodic_side_db: f64,
    /// The peak of the median pop of the texture's crackle, in dB re full scale
    /// ahead of the lane's tilt and the mix's gains, set, unless its record says
    /// otherwise, for a take's pops to peak as far under its loudness as its
    /// playlist's ticks do under their track's (LOFI-BIBLE.md §3, Texture).
    pub(crate) pop_peak_db: f64,
    /// How much every lane's gain in the mix is raised, in dB, at each of
    /// [`TIER_INTENSITIES`](crate::stream::master::TIER_INTENSITIES), which puts
    /// the style's median song at
    /// [`ROOM_LUFS`](crate::stream::master::ROOM_LUFS) in each dry room.
    /// `lofi_measure --pins` prints the levels that do.
    pub(crate) level_db: [f64; 3],
}

impl Sound {
    /// `instrument`'s of [`lead_gains_db`](Self::lead_gains_db).
    fn lead_gain_db(&self, instrument: Instrument) -> f64 {
        let mut gains = self.lead_gains_db.iter();
        (gains.find(|(on, _)| *on == instrument)).map_or(0.0, |&(_, db)| db)
    }
}

/// How deep the lanes a kick moves dip under it, in dB: the pad, the lead and the
/// comp together, since the split a playlist's dips are read on holds them in one
/// stem, and the bass.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ducks {
    pub(crate) melodic: f32,
    pub(crate) bass: f32,
}

impl Ducks {
    /// `lane`'s, if a kick moves it: none moves its own lane, nor the crackle,
    /// which is the record's own noise.
    pub(crate) fn of(self, lane: Lane) -> Option<f32> {
        match lane {
            Lane::Pad | Lane::Sparkle | Lane::Comp => Some(self.melodic),
            Lane::Bass => Some(self.bass),
            Lane::Drums | Lane::Texture => None,
        }
    }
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

/// A taped lane's recipe: its low-pass corner, the tape's drive and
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
    /// Notes, played through `voice`.
    Notes {
        events: &'a [Note],
        voice: NoteVoice,
        recipe: Recipe,
    },
    /// Drum hits.
    Hits {
        hits: &'a [Hit],
        kit: Kit,
        recipe: Recipe,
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
        Lane::Sparkle => {
            let mut recipe = sound.sparkle;
            recipe.gains.out *= gain_of_db(sound.lead_gain_db(score.lead_instrument));
            Part::Notes {
                events: &score.sparkle,
                voice: score.lead_instrument.voice(),
                recipe,
            }
        }
        Lane::Comp => Part::Notes {
            events: &score.comps[chair as usize].notes,
            voice: score.comps[chair as usize].instrument.voice(),
            recipe: sound.comp,
        },
        Lane::Bass => Part::Notes {
            events: &score.bass,
            voice: sound.bass_voice.voice(),
            recipe: sound.bass,
        },
        Lane::Drums => Part::Hits {
            hits: &score.drums,
            kit: score.kit,
            recipe: sound.drums,
        },
        Lane::Texture => Part::Crackle {
            pop_peak_db: sound.pop_peak_db,
        },
    }
}

impl Part<'_> {
    /// Whether there is anything to play: the crackle always is.
    pub(crate) fn plays(&self) -> bool {
        match *self {
            Part::Chords { chords, .. } => !chords.is_empty(),
            Part::Notes { events, .. } => !events.is_empty(),
            Part::Hits { hits, .. } => !hits.is_empty(),
            Part::Crackle { .. } => true,
        }
    }

    /// Each note's first sample in the song at `sr`, in event order: a hit's
    /// is its lead-in ahead of its time.
    pub(crate) fn onsets(&self, sr: u32) -> Vec<usize> {
        match *self {
            Part::Chords { chords, .. } => chords.iter().map(|c| onset(c.at, sr)).collect(),
            Part::Notes { events, .. } => events.iter().map(|n| onset(n.at, sr)).collect(),
            Part::Hits { hits, .. } => (hits.iter())
                .map(|h| onset(h.at, sr).saturating_sub(lead_in(h, sr)))
                .collect(),
            Part::Crackle { .. } => Vec::new(),
        }
    }

    /// Note `i` of [`onsets`](Self::onsets) at `sr`, and the gain it mixes in
    /// at; a hit draws its noise from `rng`, and one too near the song's start
    /// for its lead-in loses what would sound before it.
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
                let h = &hits[i];
                let cut = lead_in(h, sr).saturating_sub(onset(h.at, sr));
                (drum_hit(rng, h.kind, &kit, sr).split_off(cut), h.gain)
            }
            Part::Crackle { .. } => (Vec::new(), 1.0),
        }
    }
}

/// How many samples ahead of its time `hit` sounds from, at `sr`.
fn lead_in(hit: &Hit, sr: u32) -> usize {
    samples_at(drum_lead_in_s(hit.kind), sr)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compose::DrumKind;
    use crate::compose::song::tests::test_score;
    use crate::style::Style;

    /// A clap's time is its last hand's, the one a listener hears the beat on:
    /// the hands before it sound ahead of the beat, and none after.
    #[test]
    fn a_claps_last_hand_lands_on_its_time() {
        use crate::dsp::SAMPLE_RATE;
        // enough that the noise's own swings average out
        const CLAPS: usize = 64;
        const APART_S: f32 = 0.5;
        const SPAN_S: f32 = 0.002;
        let times: Vec<f32> = (1..=CLAPS).map(|i| i as f32 * APART_S).collect();
        let claps = |&at| Hit {
            at,
            kind: DrumKind::Clap,
            gain: 1.0,
        };
        let score = Score {
            drums: times.iter().map(claps).collect(),
            ..test_score(&crate::style::HIPHOP)
        };
        let part = part(&score, Lane::Drums, Chair::First);
        let mut lane = vec![0.0; samples_at((CLAPS + 1) as f32 * APART_S, SAMPLE_RATE)];
        let mut noise = NoiseStream::new(0);
        for (i, from) in part.onsets(SAMPLE_RATE).into_iter().enumerate() {
            let (clap, _) = part.note(i, &mut noise, SAMPLE_RATE);
            for (out, x) in lane[from..].iter_mut().zip(clap) {
                *out += x;
            }
        }
        let power = |past_s: f32| {
            let span = samples_at(SPAN_S, SAMPLE_RATE);
            let from = |at: &f32| samples_at(at + past_s, SAMPLE_RATE);
            let heard = times.iter().flat_map(|at| &lane[from(at)..from(at) + span]);
            heard.map(|x| x * x).sum::<f32>()
        };
        let lead_in_s = drum_lead_in_s(DrumKind::Clap);
        let [first, before, on, late] = [-lead_in_s, -SPAN_S, 0.0, lead_in_s].map(power);
        assert!(first > 4.0 * before, "none ahead: {first} then {before}");
        assert!(on > 4.0 * before, "none on the beat: {before} then {on}");
        assert!(late < on / 2.0, "one past the beat: {on} then {late}");
    }

    /// Nothing of a song sounds before its start, and a clap there still lands
    /// its last hand there.
    #[test]
    fn a_clap_on_a_songs_first_beat_loses_the_hands_before_it() {
        use crate::dsp::SAMPLE_RATE;
        let clap = |at| Hit {
            at,
            kind: DrumKind::Clap,
            gain: 1.0,
        };
        let score = Score {
            drums: vec![clap(0.0), clap(1.0)],
            ..test_score(&crate::style::HIPHOP)
        };
        let part = part(&score, Lane::Drums, Chair::First);
        let [first, second] = part.onsets(SAMPLE_RATE)[..] else {
            panic!("a clap was lost");
        };
        let [on_the_first, whole] =
            [0, 1].map(|i| part.note(i, &mut NoiseStream::new(0), SAMPLE_RATE).0);
        let beat = samples_at(1.0, SAMPLE_RATE);
        assert_eq!(first, 0);
        assert_eq!(on_the_first, whole[beat - second..]);
    }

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
        for &style in Style::ALL {
            for &instrument in style.playing.lead.instruments {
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
            let comps: Vec<_> = (style.playing.comp.iter())
                .map(|comp| comp.instrument)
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
        for &style in Style::ALL {
            let score = test_score(style);
            for lane in Lane::ALL {
                let [first, second] = Chair::ALL.map(|chair| part(&score, lane, chair));
                let one = match (&first, &second) {
                    (Part::Notes { recipe, .. }, Part::Notes { recipe: its, .. })
                    | (Part::Hits { recipe, .. }, Part::Hits { recipe: its, .. }) => recipe == its,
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

    /// Each hit plays on its song's kit, not the voices' own; a shaker, a clap
    /// and a cross-stick follow none.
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
            let of_a_kit = !matches!(
                h.kind,
                DrumKind::Shaker | DrumKind::Clap | DrumKind::CrossStick
            );
            assert_eq!(played != hit(&Kit::UNIT), of_a_kit, "hit {i}: {:?}", h.kind);
        }
    }
}
