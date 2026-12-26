//! In a process of its own, because the meter counts all threads.
use knotrail_qualify::Meter;
use std::hint::black_box;

#[global_allocator]
static METER: Meter = Meter;

#[test]
fn a_peak_is_what_is_added_at_the_most() {
    let held = black_box(vec![0_u8; 5_000]);
    let (kept, peak) = Meter::peak(|| {
        drop(black_box(vec![0_u8; 70_000]));
        black_box(vec![0_u8; 20_000])
    });
    assert!((70_000..80_000).contains(&peak), "{peak}");
    assert!(Meter::live() >= held.len() + kept.len());
    let ((), peak) = Meter::peak(|| drop(kept));
    assert_eq!(peak, 0);
}
