//! The clap, as a drum machine makes one: white noise through a band-pass,
//! its level struck several times over as a few hands land just apart, "multiple
//! successive short envelopes"
//! (<https://www.soundonsound.com/sound-advice/q-how-do-you-record-handclaps>),
//! and the last of them left to ring as the room.

use super::{choke, noise_in};
use crate::dsp::NoiseStream;
use crate::synth::samples_at;

/// The palms' band, -3 dB at its ends: a TR-909's, 1140 Hz at a Q of 1.95 by
/// one reading of its circuit
/// (<https://www.kvraudio.com/forum/viewtopic.php?p=6510980>).
const PALM_BAND: (f32, f32) = (885.0, 1470.0);
/// How many hands land, and how far apart: four, 11 ms, by the same post; the
/// Synclap's circuit spaces its four 10 to 30 ms apart
/// (<https://www.muzines.co.uk/articles/the-synclap/6177>).
const HANDS: usize = 4;
const HANDS_GAP_S: f32 = 0.011;
/// How long a clap sounds before its last hand, the one its beat is heard on:
/// a player's hands come together there, and a machine's, whose first hand is
/// struck on it, land late (opinion).
pub(super) const LEAD_IN_S: f32 = (HANDS - 1) as f32 * HANDS_GAP_S;
/// How fast a hand's level rises and falls (opinion): the fall leaves it 17 dB
/// down as the next lands, so the hands are heard apart.
const HAND_ATTACK_S: f32 = 0.0008;
const HAND_FALL: f32 = 180.0;
/// The room after the last hand: its level re a hand's and its fall, set so a
/// clap's length and brightness read where the house playlist's snares and
/// claps do (the scorecard's `snare decay ms` and `snare centroid Hz`; the PR
/// that set them holds the reading).
const ROOM_LEVEL: f32 = 0.55;
const ROOM_FALL: f32 = 26.0;
/// The skin's crack over the palms, noise of its own that only the hands carry:
/// by one account of the TR-808's clap, a second, "brilliant" noise beside its
/// band-passed one (<https://www.kvraudio.com/forum/viewtopic.php?p=4769581>).
/// Its band and level are opinion.
const CRACK_BAND: (f32, f32) = (1800.0, 5200.0);
const CRACK_LEVEL: f32 = 0.35;
/// How long a clap sounds for: past it the room holds under -35 dB.
const CLAP_S: f32 = 0.2;
/// Its level: through hiphop's drum lane, the snare's.
const LEVEL: f32 = 2.0;

/// One clap.
pub(super) fn hit(rng: &mut NoiseStream, sr: u32) -> Vec<f32> {
    let n = samples_at(CLAP_S, sr);
    let palms = noise_in(PALM_BAND, 1, n, rng, sr);
    let crack = noise_in(CRACK_BAND, 1, n, rng, sr);
    let mut clap: Vec<f32> = (palms.iter().zip(&crack).enumerate())
        .map(|(i, (palm, crack))| {
            let t = i as f32 / sr as f32;
            let (hands, room) = levels(t);
            (palm * (hands + room) + crack * CRACK_LEVEL * hands) * LEVEL
        })
        .collect();
    choke(&mut clap, sr);
    clap
}

/// The hands' level `t` seconds into a clap, and the room's.
fn levels(t: f32) -> (f32, f32) {
    let hand = ((t / HANDS_GAP_S) as usize).min(HANDS - 1);
    let since = t - hand as f32 * HANDS_GAP_S;
    let rise = 1.0 - (-since / HAND_ATTACK_S).exp();
    let hands = rise * (-since * HAND_FALL).exp();
    let room = if hand == HANDS - 1 {
        rise * ROOM_LEVEL * (-since * ROOM_FALL).exp()
    } else {
        0.0
    };
    (hands, room)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{BURST_NEAR_DB, STRUCK, band_db, burst_db, want_burst_db};
    use super::*;
    use crate::dsp::SAMPLE_RATE;

    /// Each hand lands on its own: a clap whose hands ran together is a burst
    /// of noise, a snare with no drum.
    #[test]
    fn every_hand_is_heard_apart() {
        const SPAN_S: f32 = 0.002;
        for hand in 1..HANDS {
            let from = samples_at(hand as f32 * HANDS_GAP_S - SPAN_S, SAMPLE_RATE);
            let mut noise = NoiseStream::new(1);
            let [before, after] =
                burst_db(SPAN_S, |_| hit(&mut noise, SAMPLE_RATE).split_off(from));
            let step = after - before;
            assert!(step > 6.0, "hand {hand} rises {step:.1} dB over the last");
        }
    }

    /// The room rings on after the last hand at its set level and fall: without
    /// it a clap is four clicks.
    #[test]
    fn the_room_rings_on_after_the_last_hand() {
        const SPAN_S: f32 = 0.05;
        // the last hand itself is under -50 dB by then
        const SINCE_S: f32 = 0.035;
        let from = samples_at(LEAD_IN_S + SINCE_S, SAMPLE_RATE);
        let mut noise = NoiseStream::new(1);
        let got = burst_db(SPAN_S, |_| hit(&mut noise, SAMPLE_RATE).split_off(from));
        let level = LEVEL * ROOM_LEVEL * (-SINCE_S * ROOM_FALL).exp();
        // a band-pass of order 1 passes the noise of a brickwall pi/2 as wide, the
        // integral of 1 / (1 + x^2) over half the line
        let band = [PALM_BAND.0, PALM_BAND.1].map(|hz| hz * std::f32::consts::FRAC_PI_2);
        let want = want_burst_db(level, ROOM_FALL, band.into(), SPAN_S);
        assert!(
            (got.iter().zip(want)).all(|(got, want)| (got - want).abs() < BURST_NEAR_DB),
            "{got:.1?} dB, set to {want:.1?}"
        );
    }

    /// The hands crack over the palms' band, and the room doesn't.
    #[test]
    fn only_the_hands_crack() {
        let mut noise = NoiseStream::new(1);
        let last = samples_at(HANDS as f32 * HANDS_GAP_S + 0.02, SAMPLE_RATE);
        let (mut hands, mut room) = (Vec::new(), Vec::new());
        for _ in 0..STRUCK {
            let clap = hit(&mut noise, SAMPLE_RATE);
            hands.extend_from_slice(&clap[..last]);
            room.extend_from_slice(&clap[last..]);
        }
        let crack =
            |s: &[f32]| band_db(s, (CRACK_BAND.0 * 1.5, CRACK_BAND.1)) - band_db(s, PALM_BAND);
        let more = crack(&hands) - crack(&room);
        assert!(
            more > 3.0,
            "the hands hold {more:.1} dB more crack than the room"
        );
    }
}
