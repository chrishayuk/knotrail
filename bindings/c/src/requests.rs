//! One request in, one reply out, whatever happens in between.
use crate::{
    boundary::Host,
    handles,
    refused::Refused,
    sessions, stores,
    wire::{count, text},
};
use serde_json::{json, Value};
use std::{
    any::Any,
    panic::{catch_unwind, AssertUnwindSafe},
};

/// The reply has the result under `done` or the reason under `refused`.
pub(crate) fn answer(request: &[u8], host: Option<Host>) -> Vec<u8> {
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
fn perform(request: &[u8], host: Option<Host>) -> Result<Value, Refused> {
    let request: Value = serde_json::from_slice(request).map_err(Refused::request)?;
    let request = &request;
    match text(request, "do")? {
        "open" => stores::open(request),
        "create" => stores::create(request),
        "heads" => stores::heads(request),
        "branch" => stores::branch(request),
        "attach" => stores::attach(request),
        "import" => stores::import_snapshot(request),
        "commit" => stores::commit_edits(request),
        "merge" => stores::merge_commits(request),
        "verify" => stores::verify(request),
        "describe" => stores::describe(request),
        "nodes" => stores::nodes(request),
        "row" => stores::row(request),
        "session" => sessions::open(request),
        "resume" => sessions::resume(request),
        "observe" => sessions::observe(request, host),
        "intervene" => sessions::intervene(request, host),
        "revise" => sessions::revise(request, host),
        "settle" => sessions::settle(request, host),
        "describe_session" => sessions::describe(request),
        "results" => sessions::results(request),
        "save" => sessions::save(request),
        "stop" => sessions::stop(request),
        "is_stopped" => sessions::is_stopped(request),
        "close" => handles::close(count(request, "handle")?).map(|()| Value::Null),
        #[cfg(test)]
        "panic" => panic!("asked to panic"),
        other => Err(Refused::request(format!("there is no request {other}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{knotrail_call, knotrail_free, Bytes};
    use std::ptr;

    fn asked(request: Value) -> Value {
        serde_json::from_slice(&answer(request.to_string().as_bytes(), None)).unwrap()
    }
    #[test]
    #[allow(unsafe_code)]
    fn a_panic_is_a_reply_and_a_reply_is_freed_once() {
        let request = br#"{"do":"panic"}"#;
        let mut reply = Bytes {
            data: ptr::null_mut(),
            length: 0,
        };
        // SAFETY: the request and the reply outlive the call, which has no callback,
        // and the reply is read before it is freed.
        let answer: Value = unsafe {
            knotrail_call(request.as_ptr(), request.len(), None, 0, &mut reply);
            let bytes = std::slice::from_raw_parts(reply.data, reply.length);
            let answer = serde_json::from_slice(bytes).unwrap();
            knotrail_free(&mut reply);
            knotrail_free(&mut reply);
            answer
        };
        assert_eq!(answer["refused"]["kind"], "panicked");
        assert_eq!(answer["refused"]["message"], "asked to panic");
        assert!(reply.data.is_null());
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
