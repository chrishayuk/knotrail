//! What the stored forms of receipts and checks share.
use super::{Objective, Rules, Span, Terms, Verdict};
use crate::{
    ordered2::wire::{Reader, Writer},
    pin, Error,
};

/// Verdicts as they are stored.
mod code {
    pub const REJECTED: u8 = 0;
    pub const ACCEPTED: u8 = 1;
    /// The reason follows.
    pub const INSUFFICIENT: u8 = 2;
    /// The terms follow, and the largest difference if there is one.
    pub const WITHIN: u8 = 3;
    /// The objective follows, and the scores of the original and the candidate.
    pub const PREFERRED: u8 = 4;
}
pub(super) fn write(w: &mut Writer, verdict: &Verdict) -> Result<(), Error> {
    match verdict {
        Verdict::Rejected => w.byte(code::REJECTED),
        Verdict::Accepted => w.byte(code::ACCEPTED),
        Verdict::Insufficient(missing) => {
            w.byte(code::INSUFFICIENT);
            w.blob(missing.as_bytes());
        }
        Verdict::Within { terms, furthest } => {
            if furthest.is_some_and(f64::is_nan) {
                return Err(Error::Invalid);
            }
            w.byte(code::WITHIN);
            w.blob(terms.name.as_bytes());
            w.u64(terms.version);
            w.byte(furthest.is_some().into());
            furthest.iter().for_each(|most| w.u64(most.to_bits()));
        }
        Verdict::Preferred {
            objective,
            original,
            candidate,
        } => {
            w.byte(code::PREFERRED);
            w.blob(objective.name.as_bytes());
            w.u64(objective.version);
            w.blob(original.as_bytes());
            w.blob(candidate.as_bytes());
        }
    }
    Ok(())
}
pub(super) fn read(r: &mut Reader<'_>) -> Result<Verdict, Error> {
    Ok(match r.byte()? {
        code::REJECTED => Verdict::Rejected,
        code::ACCEPTED => Verdict::Accepted,
        code::INSUFFICIENT => Verdict::Insufficient(text(r)?),
        code::WITHIN => Verdict::Within {
            terms: Terms {
                name: text(r)?,
                version: r.u64()?,
            },
            furthest: match r.byte()? {
                0 => None,
                1 => match f64::from_bits(r.u64()?) {
                    most if most.is_nan() => return Err(Error::Invalid),
                    most => Some(most),
                },
                _ => return Err(Error::Invalid),
            },
        },
        code::PREFERRED => Verdict::Preferred {
            objective: Objective {
                name: text(r)?,
                version: r.u64()?,
            },
            original: text(r)?,
            candidate: text(r)?,
        },
        _ => return Err(Error::Invalid),
    })
}
pub(super) fn write_span(w: &mut Writer, span: &Span) -> Result<(), Error> {
    if !is_possible(span) {
        return Err(Error::Invalid);
    }
    w.u64(span.from);
    w.u64(span.judged.start);
    w.u64(span.judged.end);
    Ok(())
}
pub(super) fn read_span(r: &mut Reader<'_>) -> Result<Span, Error> {
    let span = Span {
        from: r.u64()?,
        judged: r.u64()?..r.u64()?,
    };
    is_possible(&span).then_some(span).ok_or(Error::Invalid)
}
/// The ticks do not run backwards, and the candidate ran in the last of them.
/// Without a judged tick it may start where the empty range ends.
fn is_possible(span: &Span) -> bool {
    let judged = &span.judged;
    judged.start <= judged.end
        && match judged.is_empty() {
            true => span.from <= judged.end,
            false => span.from < judged.end,
        }
}
pub(super) fn write_rules(w: &mut Writer, rules: Option<&Rules>) {
    w.byte(rules.is_some().into());
    if let Some(rules) = rules {
        w.raw(&rules.operations);
        w.byte(rules.numerics.is_some().into());
        rules.numerics.iter().for_each(|pin| w.raw(pin));
    }
}
pub(super) fn read_rules(r: &mut Reader<'_>) -> Result<Option<Rules>, Error> {
    Ok(match is_there(r)? {
        true => Some(Rules {
            operations: r.pin()?,
            numerics: match is_there(r)? {
                true => Some(r.pin()?),
                false => None,
            },
        }),
        false => None,
    })
}
fn is_there(r: &mut Reader<'_>) -> Result<bool, Error> {
    match r.byte()? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(Error::Invalid),
    }
}
fn text(r: &mut Reader<'_>) -> Result<String, Error> {
    String::from_utf8(r.blob()?.to_vec()).map_err(|_| Error::Invalid)
}
/// The bytes with their digest at the end.
pub(super) fn seal(w: Writer) -> Vec<u8> {
    let mut bytes = w.finish();
    bytes.extend(pin(&bytes));
    bytes
}
/// What is left to read must be the digest of everything before it.
pub(super) fn unseal(bytes: &[u8], mut rest: Reader<'_>) -> Result<(), Error> {
    let content = &bytes[..bytes.len() - rest.rest().len()];
    if rest.pin()? != pin(content) {
        return Err(Error::Invalid);
    }
    rest.finish()
}
