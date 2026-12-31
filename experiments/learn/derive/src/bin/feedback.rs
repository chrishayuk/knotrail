//! LEARN-UNIFY-008. Consumer-measured consequences on a native branch.
#[allow(dead_code)]
#[path = "reference.rs"]
mod reference;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    reference::online::serve()
}
