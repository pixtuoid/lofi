//! `Performance`'s heap, counted by a global allocator: one test in a binary
//! of its own, so no other test's allocations land in the count.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use pixtuoid_lofi::audition::{Queue, Run, Style, performance, spans_a_form, written_songs};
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

/// The most heap a `Performance` holds playing `run`, one song over and over,
/// until its second time through has ended.
fn high_water(run: Run) -> usize {
    let controls = Controls::default();
    let mut queue = Queue::from(run.clone());
    let span = (queue.next(controls).frames() + queue.next(controls).frames()) as u64;
    // a chunk as a player renders ahead, allocated before the count starts
    let mut chunk = vec![Frame::default(); SAMPLE_RATE as usize / 2];
    let before = LIVE.load(Relaxed);
    PEAK.store(before, Relaxed);
    let mut music = performance(run, controls);
    while music.position() < span {
        let n = chunk.len().min((span - music.position()) as usize);
        music.render(&mut chunk[..n]);
    }
    PEAK.load(Relaxed) - before
}

/// The songs are named, so none that joins or leaves the list changes what the
/// test plays, and each plays into itself.
#[test]
fn a_performance_plays_two_songs_and_a_transition_within_its_heap_budget() {
    let written: Vec<(&str, Run)> = (Style::ALL.iter())
        .flat_map(|style| written_songs(style))
        .collect();
    // of every song written, a sweep of them all found the first the heaviest, and
    // the second the heaviest of those that hand their comp on
    let runs = ["the-cool-side", "two-small-knocks"].map(|name| {
        let song = written.iter().find(|&&(listed, _)| listed == name);
        song.unwrap_or_else(|| panic!("no song is called {name}"))
            .clone()
    });
    // the budget holds for a song's form, not only for one that hands no comp on and
    // neither fades nor filters
    let forms: Vec<_> = (runs.iter())
        .map(|(_, run)| Queue::from(run.clone()).next(Controls::default()).form())
        .collect();
    spans_a_form(&forms).unwrap();
    let over: Vec<String> = (runs.into_iter())
        .map(|(name, run)| (name, high_water(run)))
        .filter(|&(_, bytes)| bytes > BUDGET)
        .map(|(name, bytes)| format!("{name}: {bytes} bytes"))
        .collect();
    assert!(
        over.is_empty(),
        "the heap went over the {BUDGET}-byte budget: {over:#?}"
    );
}
