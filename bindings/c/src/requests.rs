//! One request in, one reply out, whatever happens in between.
use crate::{
    boundary::Host,
    handles,
    refused::Refused,
    sessions, stores, trials,
    wire::{count, only, text},
};
use serde_json::{json, Value};
use std::{
    any::Any,
    panic::{catch_unwind, AssertUnwindSafe},
};

/// The reply has the result under `done` or the reason under `refused`.
pub(crate) fn answer(request: Option<&[u8]>, host: Option<Host>) -> Vec<u8> {
    // Sound to go on after a panic: whatever it interrupted was locked, and a
    // lock that saw a panic refuses everyone from then on.
    let outcome = catch_unwind(AssertUnwindSafe(|| perform(request, host)));
    let outcome = outcome.unwrap_or_else(|panic| Err(Refused::panicked(said(&*panic))));
    let reply = match outcome {
        Ok(done) => json!({"done": done}),
        Err(Refused(refused)) => json!({"refused": refused}),
    };
    reply.to_string().into_bytes()
}
fn said(panic: &(dyn Any + Send)) -> &str {
    let text = panic.downcast_ref::<String>().map(String::as_str);
    let text = text.or_else(|| panic.downcast_ref::<&str>().copied());
    text.unwrap_or("the engine panicked")
}
fn perform(request: Option<&[u8]>, host: Option<Host>) -> Result<Value, Refused> {
    let request = request.ok_or_else(|| Refused::request("the length is impossible"))?;
    let request: Value = serde_json::from_slice(request).map_err(Refused::request)?;
    let request = &request;
    let name = text(request, "do")?;
    let with = |fields: &[&str], answer: &dyn Fn(&Value) -> Result<Value, Refused>| {
        only(request, name, &[&["do"], fields].concat())?;
        answer(request)
    };
    match name {
        "format" => with(&["caller"], &format),
        "open" => with(&["path"], &stores::open),
        "create" => with(&["path"], &stores::create),
        "heads" => with(&["store"], &stores::heads),
        "branch" => with(&["store", "name", "from", "commit"], &stores::branch),
        "attach" => with(&["store", "segment", "pin"], &stores::attach),
        "import" => with(
            &["store", "snapshot", "pin", "branch"],
            &stores::import_snapshot,
        ),
        "commit" => with(
            &["store", "parents", "edits", "branch"],
            &stores::commit_edits,
        ),
        "merge" => with(
            &["store", "ours", "theirs", "commits", "branch"],
            &stores::merge_commits,
        ),
        "verify" => with(&["store", "commit", "commits"], &stores::verify),
        "describe" => with(&["store", "commit"], &stores::describe),
        "nodes" => with(&["store", "commit"], &stores::nodes),
        "row" => with(&["store", "commit", "node"], &stores::row),
        "session" => with(
            &["store", "commit", "operations", "limits"],
            &sessions::open,
        ),
        "resume" => with(
            &["store", "path", "name", "operations", "capacity", "limits"],
            &sessions::resume,
        ),
        "observe" => with(&["session", "values"], &|r| sessions::observe(r, host)),
        "intervene" => with(&["session", "tick", "node", "value"], &|r| {
            sessions::intervene(r, host)
        }),
        "revise" => with(&["session", "commit"], &|r| sessions::revise(r, host)),
        "replace" => with(&["session", "values"], &|r| sessions::replace(r, host)),
        "demand" => with(&["session", "tick", "nodes"], &|r| {
            sessions::demand(r, host)
        }),
        "settle" => with(&["session"], &|r| sessions::settle(r, host)),
        "probe" => with(&["session", "steps", "tick", "nodes", "blockers"], &|r| {
            sessions::probe(r, host)
        }),
        "trial" => with(
            &["session", "region", "edits", "cases", "watched", "needed"],
            &|r| trials::compare(r, host),
        ),
        "configure" => with(
            &["session", "on_demand", "logical", "physical"],
            &sessions::configure,
        ),
        "spent" => with(&["session"], &sessions::spent),
        "blockers" => with(&["session", "tick", "node"], &sessions::blockers),
        "replaced" => with(&["session", "nodes"], &sessions::replaced),
        "describe_session" => with(&["session"], &sessions::describe),
        "results" => with(&["session", "tick", "nodes"], &sessions::results),
        "save" => with(&["session", "path", "name", "capacity"], &sessions::save),
        "saved" => with(&["path", "name", "session"], &sessions::saved),
        "stop" => with(&["session"], &sessions::stop),
        "is_stopped" => with(&["session"], &sessions::is_stopped),
        "close" => with(&["handle"], &|request| {
            handles::close(count(request, "handle")?).map(|()| Value::Null)
        }),
        #[cfg(any(test, feature = "panic"))]
        "panic" => with(&["session"], &|request| match request["session"] {
            Value::Null => panic!("asked to panic"),
            _ => sessions::panic(request),
        }),
        other => Err(Refused::request(format!("there is no request {other}"))),
    }
}
/// The format of requests and replies. Raise it, here and in every package, when
/// a caller of the last one would be misunderstood.
const FORMAT: u64 = 1;

/// Agree on the format before anything else. Both sides compare.
fn format(request: &Value) -> Result<Value, Refused> {
    match count(request, "caller")? {
        FORMAT => Ok(FORMAT.into()),
        caller => Err(Refused::format(FORMAT, caller)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{handles::Held, knotrail_call, knotrail_free, Bytes};
    use std::ptr;

    /// Run operations if the request needs it. Every one gives a zero, or fails
    /// if the context is not zero.
    #[allow(unsafe_code)]
    fn called(request: &Value, context: u64) -> Value {
        unsafe extern "C" fn host(context: u64, _: *const u8, _: usize, reply: *mut Bytes) {
            let bytes: &'static [u8] = match context {
                0 => br#"{"value":"00"}"#,
                _ => br#"{"error":"no"}"#,
            };
            let (data, length) = (bytes.as_ptr().cast_mut(), bytes.len());
            // SAFETY: the library gives a place for the reply, and only reads what
            // is there.
            unsafe { reply.write(Bytes { data, length }) }
        }
        let request = request.to_string();
        let mut reply = Bytes {
            data: ptr::null_mut(),
            length: 0,
        };
        // SAFETY: the request and the reply outlive the call, the host keeps to the
        // contract, and the reply is read before it is freed, twice.
        unsafe {
            knotrail_call(
                request.as_ptr(),
                request.len(),
                Some(host),
                context,
                &mut reply,
            );
            let bytes = std::slice::from_raw_parts(reply.data, reply.length);
            let answer = serde_json::from_slice(bytes).unwrap();
            knotrail_free(&mut reply);
            knotrail_free(&mut reply);
            assert!(reply.data.is_null());
            answer
        }
    }
    fn asked(request: Value) -> Value {
        serde_json::from_slice(&answer(Some(request.to_string().as_bytes()), None)).unwrap()
    }
    #[test]
    fn a_panic_is_a_reply_and_a_reply_is_freed_once() {
        let answer = called(&json!({"do": "panic"}), 0);
        assert_eq!(answer["refused"]["kind"], "panicked");
        assert_eq!(answer["refused"]["message"], "asked to panic");
    }
    #[test]
    fn a_session_forgets_its_host_once_a_call_returns() {
        let store = asked(json!({"do": "open"}))["done"].clone();
        let put = json!({"edit": "put_node", "id": 1, "label": "A", "origin": 1, "properties": []});
        let commit = json!({"do": "commit", "store": store, "parents": [], "edits": [put]});
        let session = json!({"do": "session", "store": store, "commit": asked(commit)["done"],
            "operations": {"version": "00".repeat(32)},
            "limits": {"operations": 9, "remembered": 0}});
        let session = asked(session)["done"].as_u64().unwrap();
        let Ok(Held::Session(running)) = handles::find(session) else {
            panic!("no session {session}");
        };
        let observe = json!({"do": "observe", "session": session, "values": []});
        for (context, kind) in [(1, "refused"), (0, "done")] {
            assert!(called(&observe, context)[kind].is_array() == (kind == "done"));
            assert!(!running.is_attached(), "{kind}");
        }
    }
    #[test]
    fn requests_that_make_no_sense_are_refused() {
        let store = asked(json!({"do": "open"}))["done"].clone();
        let declared = json!({"label": "A", "origin": 1, "properties": [["a", "int", 1.5]]});
        let mut put = declared.clone();
        put["edit"] = "put_node".into();
        put["id"] = 1.into();
        for request in [
            json!(null),
            json!([]),
            json!({"do": "nothing"}),
            json!({"do": "row", "store": store, "commit": "00", "node": 1}),
            json!({"do": "row", "store": store, "commit": "zz".repeat(32), "node": 1}),
            json!({"do": "row", "store": store, "commit": "é".repeat(32), "node": 1}),
            json!({"do": "row", "store": store, "commit": "00".repeat(32), "node": -1}),
            json!({"do": "commit", "store": store, "parents": [], "edits": [put]}),
            json!({"do": "commit", "store": store, "parents": [], "edits": [], "branch": "main"}),
            json!({"do": "observe", "session": store, "values": []}),
        ] {
            let reply = asked(request.clone());
            assert_eq!(reply["refused"]["kind"], "request", "{request}");
        }
        let close = json!({"do": "close", "handle": store});
        assert_eq!(asked(close.clone()), json!({"done": null}));
        assert_eq!(asked(close)["refused"]["kind"], "closed");
    }
}
