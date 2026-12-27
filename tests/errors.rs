//! Every failure says what happened and leads to its cause.
#![cfg(feature = "compute")]
use knotrail::{
    compute::{Measure, Refusal, Resource},
    ordered2::Failure,
    snapshot::Error,
    substitution::{self, Misfit},
};
use std::error;

/// The message of an error and of everything behind it.
fn told(error: impl error::Error + 'static) -> Vec<String> {
    let first: &(dyn error::Error + 'static) = &error;
    std::iter::successors(Some(first), |e| e.source())
        .map(ToString::to_string)
        .collect()
}

#[test]
fn a_question_mark_turns_every_failure_into_a_boxed_error() {
    fn boxed<E: error::Error + 'static>(error: E) -> Box<dyn error::Error> {
        (|| -> Result<(), Box<dyn error::Error>> { Err(error)? })().unwrap_err()
    }
    assert!(boxed(Error::Missing).is::<Error>());
    assert!(boxed(Failure::from(Error::Missing)).is::<Failure>());
    assert!(boxed(Refusal::<String>::Cycle).is::<Refusal<String>>());
    let misfit = substitution::Refusal::<String>::Misfit(Misfit::Unchanged);
    assert!(boxed(misfit).is::<substitution::Refusal<String>>());
}
/// What SQLite says of a file that is no database.
#[cfg(feature = "sqlite")]
fn database() -> rusqlite::Error {
    let code = rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_NOTADB);
    rusqlite::Error::SqliteFailure(code, None)
}
#[test]
fn a_failure_names_its_cause_once() {
    let missing = Error::Missing.to_string();
    // The message is enough by itself, and so is a report of the whole chain.
    let file = told(Failure::from(std::io::ErrorKind::NotFound));
    assert!(file[0].starts_with("a file or other destination failed: "));
    let pass = told(Refusal::<String>::from(Error::Missing));
    assert_eq!(pass, [format!("the graph cannot be used: {missing}")]);
    let not_found = std::io::Error::from(std::io::ErrorKind::NotFound).to_string();
    for (chain, cause) in [
        (
            told(Failure::from(std::io::ErrorKind::NotFound)),
            &not_found,
        ),
        (told(Failure::from(Error::Missing)), &missing),
        #[cfg(feature = "sqlite")]
        (
            told(knotrail::ordered2::Failure::Database(database())),
            &database().to_string(),
        ),
        (
            told(substitution::Refusal::<String>::from(Error::Missing)),
            &missing,
        ),
    ] {
        assert_eq!(
            chain.join("\n").matches(cause.as_str()).count(),
            1,
            "{chain:?}"
        );
    }
}
#[test]
fn a_refusing_operation_is_named_with_its_reason() {
    let refused = Refusal::Operation {
        node: 7,
        tick: 2,
        error: "no price",
    };
    assert_eq!(told(refused), ["operation 7 refused at tick 2: no price"]);
    let budget = Refusal::<String>::Budget(Measure::Logical, Resource::Reads);
    assert_eq!(told(budget), ["the budget has too few logical reads"]);
}
