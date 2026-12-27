#![cfg(feature = "compute")]
//! Bytes that one codec wrote are never read by another one.
mod learning;
#[allow(dead_code)] // Its own codec and its comparisons are for the other tests.
mod logged;

use knotrail::{compute::*, ordered2::*, pin, Pin};
use learning::{base, build, LIMITS};
use logged::{Pupil, LINEAGE, PROMPT};
use std::{
    fmt::Display,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};

/// Both read any eight bytes, each as another number.
#[derive(Default)]
struct Words {
    is_big: bool,
    decoded: AtomicUsize,
}
impl Words {
    fn big() -> Self {
        Self {
            is_big: true,
            ..Self::default()
        }
    }
}
impl Codec for Words {
    type Value = f64;
    fn version(&self) -> Pin {
        [u8::from(self.is_big); 32]
    }
    fn encode(&self, value: &f64) -> Vec<u8> {
        match self.is_big {
            true => value.to_be_bytes().to_vec(),
            false => value.to_le_bytes().to_vec(),
        }
    }
    fn decode(&self, bytes: &[u8]) -> Option<f64> {
        self.decoded.fetch_add(1, Relaxed);
        let bytes = bytes.try_into().ok()?;
        Some(match self.is_big {
            true => f64::from_be_bytes(bytes),
            false => f64::from_le_bytes(bytes),
        })
    }
}
/// The log with one more entry, which says that another contract holds.
fn with_contract(log: &Log, contract: &ExecutionContract) -> Log {
    let last = log.entries().last().unwrap();
    let content = contract.encode();
    let bytes = [
        &(last.number() + 1).to_le_bytes()[..],
        &[Kind::Contract as u8],
        &last.commit(),
        &[0],
        &(content.len() as u64).to_le_bytes(),
        &content,
    ]
    .concat();
    let digest = pin(&[&b"knotrail.log.4"[..], &last.digest(), &bytes].concat());
    let entries = log.entries().iter();
    let entries = entries.map(|entry| (entry.as_bytes().to_vec(), entry.digest()));
    Log::read(entries.chain([(bytes, digest)])).unwrap()
}
fn assert_refused<T, E: Display>(made: Result<T, Unmade<E>>, codec: &Words, at: u64) {
    let Err(refused) = made else {
        panic!("another codec read the log");
    };
    let message = refused.to_string();
    assert!(
        matches!(refused, Unmade::Contract { entry, .. } if entry == at),
        "{message}"
    );
    assert!(message.ends_with("another contract: codec"), "{message}");
    assert_eq!(codec.decoded.load(Relaxed), 0, "{message}");
}
#[test]
fn another_codec_is_refused_before_it_decodes_anything() {
    let mut store = Store::new();
    let first = build(&mut store, &[], &base(0.0));
    let (little, big) = (Words::default(), Words::big());
    let (of_session, of_evolution) = {
        let graph = Graph::open(&store, first).unwrap();
        let mut session = Session::new(Pupil::default(), &graph, LIMITS).unwrap();
        session.observe(&graph, [(PROMPT, 5.0)]).unwrap();
        let mut evolution = Evolution::new(Pupil::default(), &graph, LIMITS).unwrap();
        evolution.observe(&mut store, [(PROMPT, 5.0)]).unwrap();
        (
            Log::of(LINEAGE, "s", &little, &session).unwrap().0,
            Log::of(LINEAGE, "e", &little, evolution.session())
                .unwrap()
                .0,
        )
    };
    // The contract changed later. Neither codec may read all of it.
    let other = ExecutionContract::of(&Pupil::default(), &big);
    let changed_session = with_contract(&of_session, &other);
    let changed_evolution = with_contract(&of_evolution, &other);
    for (log, codec, at) in [
        (&of_session, &big, 0),
        (&changed_session, &big, 0),
        (&changed_session, &little, 2),
    ] {
        let made = log.session(Pupil::default(), codec, &store, LIMITS, Budget::UNLIMITED);
        assert_refused(made, codec, at);
    }
    for (log, codec, at) in [
        (&of_evolution, &big, 0),
        (&changed_evolution, &big, 0),
        (&changed_evolution, &little, 2),
    ] {
        let made = log.evolution(
            Pupil::default(),
            codec,
            &mut store,
            LIMITS,
            Budget::UNLIMITED,
        );
        assert_refused(made, codec, at);
    }
    // The right one reads what was written.
    let made = of_session.session(Pupil::default(), &little, &store, LIMITS, Budget::UNLIMITED);
    assert!(made.is_ok());
    assert!(little.decoded.load(Relaxed) > 0);
    let bytes = little.encode(&5.0);
    assert_eq!(little.decode(&bytes), Some(5.0));
    assert_ne!(big.decode(&bytes), Some(5.0));
}
