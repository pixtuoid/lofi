//! `Performance`'s heap, counted by a global allocator: one test in a binary
//! of its own, so no other test's allocations land in the count.

use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use pixtuoid_lofi::audition::{Pick, Queue, Run, Style, performance, written_songs};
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

/// How many of the songs that hold their notes longest are played: the fewest that
/// took in the heaviest song of all when the PR that set it measured every one.
const PLAYED: usize = 5;

/// How long `run`'s song holds its notes, for ordering songs by it: each part's
/// longest, in sixteenths, summed, over the tempo. A lane mixes a note whole as it is
/// struck, so its longest is the least its buffer holds, and those buffers are most of
/// the heap. The second comp counts beside the first, though the two share a lane: were
/// each given a buffer, a song with both would be the heaviest.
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
            let lasts: u16 = lasts.parse().expect("a note lasts sixteenths");
            let longest = longest.entry(part).or_default();
            *longest = lasts.max(*longest);
        }
    }
    // or a new format would leave every song at 0, and the first listed would play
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
fn the_songs_with_the_longest_notes_play_into_themselves_within_the_heap_budget() {
    let mut songs: Vec<(f32, &str, Run)> = (Style::ALL.iter())
        .flat_map(|style| written_songs(style))
        .map(|(name, run)| (held(&run), name, run))
        .collect();
    songs.sort_by(|(a, ..), (b, ..)| b.total_cmp(a));
    let over: Vec<String> = (songs.iter().take(PLAYED))
        .map(|(_, name, run)| (name, high_water(run)))
        .filter(|&(_, bytes)| bytes > BUDGET)
        .map(|(name, bytes)| format!("{name}: {bytes} bytes"))
        .collect();
    assert!(
        over.is_empty(),
        "the heap went over the {BUDGET}-byte budget: {over:#?}"
    );
}
