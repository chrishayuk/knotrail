#![cfg(feature = "digest")]
//! The digest that names content is SHA-256.
use knotrail::pin;

fn hex(bytes: &[u8]) -> String {
    pin(bytes).iter().map(|x| format!("{x:02x}")).collect()
}
/// The examples of FIPS 180-4, which do not come from this crate.
#[test]
fn a_digest_matches_the_published_vectors() {
    assert_eq!(
        hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
    assert_eq!(
        hex(&vec![b'a'; 1_000_000]),
        "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
    );
}
