#![cfg(all(feature = "compute", feature = "sqlite"))]
//! The three parts of what a consumer's results rest on, and what a change of
//! each does to saved results.
use knotrail::{
    compute::{
        Archive, Call, Codec, ExecutionContract, Operations, Options, Session, CAUSE_VERSION,
    },
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Store},
    pin, Error, Id, Pin,
};
use std::{env, fs, process, sync::Arc};

const NAME: &str = "main";
const ALL: [Id; 2] = [1, 2];
const UP: Option<&[u8]> = Some(b"rounds up");
const DOWN: Option<&[u8]> = Some(b"rounds down");

/// Halves 3 as its numerical rules say, and adds one for what it reads.
struct Halves(Option<&'static [u8]>);
impl Operations for Halves {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn numerics(&self) -> Option<Pin> {
        self.0.map(pin)
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        let half = if self.0 == UP { 2 } else { 1 };
        Ok(half + call.inputs.iter().filter_map(|i| i.value()).sum::<u64>())
    }
}
#[derive(Clone, Copy)]
enum Words {
    Little,
    Big,
}
impl Codec for Words {
    type Value = u64;
    fn version(&self) -> Pin {
        [*self as u8 + 2; 32]
    }
    fn encode(&self, value: &u64) -> Vec<u8> {
        match self {
            Self::Little => value.to_le_bytes(),
            Self::Big => value.to_be_bytes(),
        }
        .to_vec()
    }
    /// Every eight bytes are a number to both.
    fn decode(&self, bytes: &[u8]) -> Option<u64> {
        let bytes = bytes.try_into().ok()?;
        Some(match self {
            Self::Little => u64::from_le_bytes(bytes),
            Self::Big => u64::from_be_bytes(bytes),
        })
    }
}
#[test]
fn a_result_is_used_only_under_the_numerics_and_the_codec_that_made_it() {
    let dir = env::temp_dir().join(format!("knotrail-contract-{}", process::id()));
    fs::create_dir(&dir).unwrap();
    let mut store = Store::new();
    let body = |label| Body::new(label, 1, &[]).unwrap();
    let read = EdgeDecl {
        id: 1,
        target: 1,
        port: 0,
        weight: 1.0,
        body: body("Reads"),
    };
    let edits = [
        Edit::PutNode(1, body("Half")),
        Edit::PutNode(2, body("Half")),
        Edit::SetRow(2, vec![read]),
    ];
    let tip = commit(&store, &[], &edits).unwrap();
    let tip = tip.admit(&mut store).unwrap();
    let graph = Graph::open(&store, tip).unwrap();
    // Continues what is saved, and saves it. Gives what ran, how many results
    // were unusable, and the values.
    let go_on = |numerics, codec: Words| {
        let archive = Arc::new(Archive::open(&dir.join(NAME), codec, 1 << 20).unwrap());
        let resumed = archive.resume(NAME, Halves(numerics), &store, Options::DEFAULT);
        let mut session = resumed.unwrap().unwrap();
        let ran = session.settle(&graph).unwrap().ran();
        archive.save(NAME, &session).unwrap();
        let values = ALL.map(|id| *session.value(0, id).unwrap());
        (ran, archive.rejected(), values)
    };
    let archive = Archive::open(&dir.join(NAME), Words::Little, 1 << 20).unwrap();
    let mut session = Session::new(Halves(None), &graph, Options::DEFAULT).unwrap();
    session.observe(&graph, []).unwrap();
    archive.save(NAME, &session).unwrap();

    assert_eq!(go_on(None, Words::Little), (0, 0, [1, 2]));
    // Declaring rules is a change, also if the values stay the same.
    assert_eq!(go_on(DOWN, Words::Little), (2, 0, [1, 2]));
    assert_eq!(go_on(UP, Words::Little), (2, 0, [2, 4]));
    assert_eq!(go_on(UP, Words::Little), (0, 0, [2, 4]));
    // Another codec would read these as other numbers. Its own take their place.
    let (ran, unusable, values) = go_on(UP, Words::Big);
    assert_eq!((ran, unusable > 0, values), (2, true, [2, 4]));
    assert_eq!(go_on(UP, Words::Big), (0, 0, [2, 4]));
    fs::remove_dir_all(&dir).unwrap();
}
#[test]
fn the_bytes_of_a_contract_are_pinned() {
    assert_eq!(CAUSE_VERSION, 2);
    let none = ExecutionContract::of(&Halves(None), &Words::Little);
    let up = ExecutionContract::of(&Halves(UP), &Words::Little);
    let lead = [&19u64.to_le_bytes()[..], b"knotrail.contract.1"].concat();
    let parts = [&lead[..], &[1; 32], &[2; 32]].concat();
    assert_eq!(none.encode(), [&parts[..], &[0]].concat());
    let rules = pin(b"rounds up");
    assert_eq!(up.encode(), [&parts[..], &[1], &rules].concat());

    // Each part alone makes another contract.
    let others = [
        ExecutionContract {
            operations: [9; 32],
            ..up
        },
        ExecutionContract::of(&Halves(UP), &Words::Big),
        ExecutionContract::of(&Halves(DOWN), &Words::Little),
        none,
    ];
    for contract in others.into_iter().chain([up]) {
        let bytes = contract.encode();
        assert_eq!(ExecutionContract::decode(&bytes), Ok(contract));
        assert_eq!(bytes == up.encode(), contract == up);
        for len in 0..bytes.len() {
            assert!(ExecutionContract::decode(&bytes[..len]).is_err());
        }
        let longer = [&bytes[..], &[0]].concat();
        assert!(ExecutionContract::decode(&longer).is_err());
    }
    let mut unclear = up.encode();
    unclear[parts.len()] = 2;
    assert_eq!(ExecutionContract::decode(&unclear), Err(Error::Invalid));
    let mut later = up.encode();
    later[lead.len() - 1] = b'2';
    assert_eq!(ExecutionContract::decode(&later), Err(Error::Unsupported));
}
