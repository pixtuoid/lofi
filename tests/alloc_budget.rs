//! `Performance`'s heap, counted by a global allocator: one test in a binary
//! of its own, so no other test's allocations land in the count.

use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use pixtuoid_lofi::audition::{Pick, Queue, Run, Style, performance, spans_a_form, written_songs};
use pixtuoid_lofi::dsp::SAMPLE_RATE;
use pixtuoid_lofi::{Controls, Frame};

/// The most heap a `Performance` may hold at once, in bytes: the highest
/// high-water this test measured plus 25 % (opinion), both of which the PR
/// that set it records.
const BUDGET: usize = 13_939_765;

/// Bytes allocated and not yet freed, and the most there have been.
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

/// The system allocator, counting.
struct Counting;

#[expect(
    unsafe_code,
    reason = "a `GlobalAlloc` is an unsafe trait, and only one sees every allocation"
)]
// SAFETY: each method only counts, then hands `System` the caller's own
// arguments, so `System`'s guarantees are this allocator's.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let live = LIVE.fetch_add(layout.size(), Relaxed) + layout.size();
        PEAK.fetch_max(live, Relaxed);
        // SAFETY: `alloc`'s contract is the caller's, passed on unchanged.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Relaxed);
        // SAFETY: `ptr` came from `alloc` above, which `System` served.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// How many of the songs that hold their notes longest are played: enough that the
/// heaviest one left out is over them by less than [`BUDGET`]'s margin, as the PR
/// that set it measured.
const PLAYED: usize = 4;

/// How long `run`'s song holds its notes, for ordering songs by it: each lane's
/// longest, in sixteenths, summed, over the tempo. A lane mixes a note whole as it is
/// struck, so its longest sizes its buffer, and those buffers are most of the heap.
fn held(run: &Run) -> f32 {
    let Run::Written(song, _) = run else {
        unreachable!("a written song's run is it alone");
    };
    let mut longest: BTreeMap<&str, u16> = BTreeMap::new();
    let listing = song.listing();
    for line in &listing {
        // `lofi_desk list`'s help gives the format: a chord has a name for its pitch,
        // a drum's hit neither
        if let [part, _, _, midi, lasts] = line.split(' ').collect::<Vec<_>>()[..]
            && midi.parse::<u8>().is_ok()
        {
            // the comps take turns in one lane
            let lane = if part == "comp2" { "comp" } else { part };
            let lasts: u16 = lasts.parse().expect("a note lasts sixteenths");
            let longest = longest.entry(lane).or_default();
            *longest = lasts.max(*longest);
        }
    }
    // or a new format would leave every song at 0, and the pick to the list's order
    assert!(!longest.is_empty(), "no note in {listing:#?}");
    f32::from(longest.values().sum::<u16>()) / pick(run).score().bpm()
}

/// The song `run` plays.
fn pick(run: &Run) -> Pick {
    Queue::from(run.clone()).next(Controls::default())
}

/// The most heap a `Performance` holds playing `run`, one song over and over, until
/// its second time through has ended: an ended song that kept its heap would show at
/// the second's heaviest note.
fn high_water(run: &Run) -> usize {
    let span = 2 * pick(run).frames() as u64;
    // a chunk as a player renders ahead, allocated before the count starts
    let mut chunk = vec![Frame::default(); SAMPLE_RATE as usize / 2];
    let before = LIVE.load(Relaxed);
    PEAK.store(before, Relaxed);
    let mut music = performance(run.clone(), Controls::default());
    while music.position() < span {
        let n = chunk.len().min((span - music.position()) as usize);
        music.render(&mut chunk[..n]);
    }
    PEAK.load(Relaxed) - before
}

#[test]
fn the_heaviest_songs_play_into_themselves_within_the_heap_budget() {
    let mut songs: Vec<(&str, Run)> = (Style::ALL.iter())
        .flat_map(|style| written_songs(style))
        .collect();
    songs.sort_by(|(_, a), (_, b)| held(b).total_cmp(&held(a)));
    // the budget holds for a song's form too, not only for songs that hand no comp on
    // or neither fade nor filter
    let formed = songs
        .iter()
        .position(|(_, run)| spans_a_form([&pick(run).form()]).is_ok());
    let formed = formed.expect("a song hands its comp on, and fades or filters");
    let over: Vec<String> = (songs.iter().enumerate())
        .filter(|&(i, _)| i < PLAYED || i == formed)
        .map(|(_, (name, run))| (name, high_water(run)))
        .filter(|&(_, bytes)| bytes > BUDGET)
        .map(|(name, bytes)| format!("{name}: {bytes} bytes"))
        .collect();
    assert!(
        over.is_empty(),
        "the heap went over the {BUDGET}-byte budget: {over:#?}"
    );
}
