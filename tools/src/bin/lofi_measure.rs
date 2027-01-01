//! The constants the source pins to a run's measurement, measured again: the
//! plate's sends and each style's levels, each printed beside the value the
//! source holds. A sound change moves them.

use pixtuoid_lofi::Controls;
use pixtuoid_lofi::audition::{self, Lane, ROOM_LUFS, Style, TIER_INTENSITIES};

fn main() {
    sends();
    levels();
}

/// The plate's sends, shared by every style: midway between the furthest two of
/// the styles' own, so the style worst served is as near its depth as one send
/// lets it be. A style's own puts its return as far under its dry lane on the
/// fold as `plate.rs` asks, from what it reads at unity.
fn sends() {
    println!("// the plate's sends, from each style's returns at unity");
    let returns: Vec<_> = (Style::ALL.iter())
        .map(|&style| (style.name(), audition::returns_under(style)))
        .collect();
    for lane in Lane::ALL {
        let Some((held, under)) = audition::plate_wet(lane) else {
            continue;
        };
        let own: Vec<(&str, f64)> = (returns.iter())
            .filter_map(|(style, returns)| {
                let &(_, gap) = returns.iter().find(|&&(read, _)| read == lane)?;
                Some((*style, gap - under))
            })
            .collect();
        let least = own.iter().map(|&(_, send)| send).fold(f64::MAX, f64::min);
        let most = own.iter().map(|&(_, send)| send).fold(f64::MIN, f64::max);
        println!(
            "{}_SEND_DB: {:.1}, // held {held:.1}; for a return {under} LU under, each style's own: {own:.1?}",
            lane.name().to_uppercase(),
            f64::midpoint(least, most)
        );
    }
}

/// The levels that play each style's median song at [`ROOM_LUFS`] in each room.
fn levels() {
    println!("// each style's levels, from how loud it plays the rooms");
    for &style in Style::ALL {
        let held = audition::held_levels(style);
        let rooms = TIER_INTENSITIES.map(|intensity| {
            audition::style_lufs(style, Controls::default().with_intensity(intensity))
        });
        let level: [f64; 3] = std::array::from_fn(|room| held[room] + ROOM_LUFS - rooms[room]);
        println!(
            "level_db: {level:.1?}, // {}: held {held:.1?}; its rooms read {rooms:.2?} LUFS, for {ROOM_LUFS}",
            style.name()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_studys_tempo_prior_is_the_middle_of_lofi_bibles_sweet_spot() {
        let bible = include_str!("../../../.claude/skills/procedural-lofi/reference/LOFI-BIBLE.md");
        let study = include_str!("../../../.claude/skills/procedural-lofi/study/analyze.py");
        let (lo, hi) = (74.0, 80.0);
        for (file, text, says) in [
            ("LOFI-BIBLE.md", bible, format!("sweet spot, {lo}–{hi},")),
            (
                "analyze.py",
                study,
                format!("PRIOR_BPM = {:?}", f64::midpoint(lo, hi)),
            ),
        ] {
            assert!(text.contains(&says), "{file} no longer reads {says:?}");
        }
    }

    #[test]
    fn takes_render_inside_lofi_bibles_loudness_target() {
        let bible = include_str!("../../../.claude/skills/procedural-lofi/reference/LOFI-BIBLE.md");
        let row = (bible.lines())
            .find_map(|line| line.strip_prefix("- **Loudness**: **"))
            .expect("LOFI-BIBLE.md has a loudness row");
        let target = row
            .split(" LUFS")
            .next()
            .unwrap_or_default()
            .replace('−', "-");
        let [lo, hi] = [0, 1].map(|i| {
            (target.split(" to ").nth(i))
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or_else(|| panic!("LOFI-BIBLE.md's loudness row reads {target:?}"))
        });
        assert!(
            (lo..=hi).contains(&audition::TARGET_LUFS),
            "{} LUFS outside {lo}..={hi}",
            audition::TARGET_LUFS
        );
    }

    #[test]
    fn the_bass_window_is_lofi_bibles_r7() {
        let bible = include_str!("../../../.claude/skills/procedural-lofi/reference/LOFI-BIBLE.md");
        let low = audition::BASS_LOW;
        let high = low + audition::OCTAVE - 1;
        let row = format!("bass root **{low}–{high}**");
        assert!(
            bible.contains(&row),
            "LOFI-BIBLE.md no longer reads {row:?}"
        );
    }
}
