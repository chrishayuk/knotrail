//! A day of payments, of which an early one turns out wrong.
//!
//! Every payment depends on what its payer holds by then, so a wrong amount can
//! let later payments bounce, and those can let others bounce. Only the ones
//! that are reached run again.
//!
//! cargo run --release --example correction -- 100000
#[allow(dead_code)]
mod support;

use knotrail::replay::{Bounds, Refused, Replay, Steps, View};
use std::time::Instant;
use support::{finish, Outcome};

/// Payments per account, on average.
const TURNOVER: u64 = 4;
const DEPOSIT: i64 = 100;

#[derive(Clone, Copy)]
enum Event {
    Deposit { to: u64, amount: i64 },
    Payment { from: u64, to: u64, amount: i64 },
}
struct Bank;
impl Steps for Bank {
    type Step = Event;
    /// An account.
    type Key = u64;
    type Topic = ();
    /// What it holds.
    type Value = i64;
    type Error = Refused;
    fn topic(_: &u64) {}
    fn run(&self, event: &Event, state: &mut View<'_, Self>) -> Result<(), Refused> {
        let (to, amount) = match *event {
            Event::Deposit { to, amount } => (to, amount),
            Event::Payment { from, to, amount } => {
                let held = state.get(&from)?.unwrap_or(0);
                if held < amount {
                    return Ok(());
                }
                state.set(from, held - amount);
                (to, amount)
            }
        };
        let held = state.get(&to)?.unwrap_or(0);
        state.set(to, held + amount);
        Ok(())
    }
}
fn day(events: u64) -> impl Iterator<Item = Event> {
    let accounts = (events / TURNOVER).max(2);
    let deposits = (0..accounts).map(|to| Event::Deposit {
        to,
        amount: DEPOSIT,
    });
    let payments = (accounts..events).map(move |n| {
        // Spread without a random generator, so that every run is the same.
        let mixed = n.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let from = (mixed >> 20) % accounts;
        Event::Payment {
            from,
            to: (from + 1 + (mixed >> 40) % (accounts - 1)) % accounts,
            amount: 1 + ((mixed >> 8) % DEPOSIT as u64) as i64,
        }
    });
    deposits.chain(payments)
}
fn run() -> Outcome<()> {
    let events = std::env::args().nth(1).map_or(Ok(10_000), |n| n.parse())?;
    let free = Bounds::default();
    let start = Instant::now();
    let mut bank = Replay::new(Bank);
    for event in day(events) {
        bank.push(event, &free)?;
    }
    let pushed = start.elapsed();
    println!("{events} events in {pushed:.2?}");

    // The first deposit was entered with one digit too few.
    let wrong = Event::Deposit {
        to: 0,
        amount: DEPOSIT / 10,
    };
    let start = Instant::now();
    let report = bank.trial([(0, Some(wrong))], &free, |_, report| report.clone())?;
    println!(
        "What if: {} events ran, {} accounts differ, {:.2?} with taking it back",
        report.ran.len(),
        report.changed.len(),
        start.elapsed()
    );
    let start = Instant::now();
    let report = bank.amend([(0, Some(wrong))], &free)?;
    println!("Corrected in {:.2?}", start.elapsed());

    // The same as running all of it with the right amount from the start.
    let mut fresh = Replay::new(Bank);
    for event in std::iter::once(wrong).chain(day(events).skip(1)) {
        fresh.push(event, &free)?;
    }
    for account in 0..events {
        assert_eq!(bank.get(&account), fresh.get(&account));
    }
    assert!(report.ran.len() as u64 <= events);
    println!("Every account equals a new run of all events");
    Ok(())
}
fn main() {
    finish(run());
}
