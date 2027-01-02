#![cfg(feature = "compute")]
//! The three parts of what a consumer's results rest on, and their bytes.
use knotrail::{
    compute::{Call, Codec, ExecutionContract, Operations, CAUSE_VERSION},
    pin, Error, Pin,
};

const UP: Option<&[u8]> = Some(b"rounds up");
const DOWN: Option<&[u8]> = Some(b"rounds down");

/// Halves 3 as its numerical rules say.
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
    fn run(&self, _: Call<'_, u64>) -> Result<u64, ()> {
        Ok(if self.0 == UP { 2 } else { 1 })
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
