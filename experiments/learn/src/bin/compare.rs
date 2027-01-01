use knotrail_learn::*;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::json;
use std::{
    cell::RefCell,
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdout, Command, Stdio},
    time::Instant,
};

struct Adapter {
    script: String,
    root: String,
    times: RefCell<Vec<u128>>,
}
struct Worker {
    child: Child,
    output: BufReader<ChildStdout>,
    started: Instant,
    remaining: usize,
}
fn invalid(e: impl ToString) -> Failure {
    Failure::Invalid(e.to_string())
}
impl Worker {
    fn request<T: DeserializeOwned>(&mut self, op: &str, arg: impl Serialize) -> Result<T> {
        let input = self.child.stdin.as_mut().unwrap();
        writeln!(input, "{}", json!([op, arg])).map_err(invalid)?;
        input.flush().map_err(invalid)?;
        let mut line = String::new();
        self.output.read_line(&mut line).map_err(invalid)?;
        serde_json::from_str(&line).map_err(|e| invalid(format!("{op} failed: {e}")))
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.child.stdin.take();
        let _ = self.child.wait();
    }
}
impl Subject for Adapter {
    type Run = Worker;
    fn reopen(&self, plan: &Plan) -> Result<Worker> {
        let started = Instant::now();
        let mut child = Command::new("python3")
            .args(["-B", &self.script, &self.root])
            .env("ZERO_PROBE", std::env::var("ZERO_PROBE").map_err(invalid)?)
            .env("PYTHONHASHSEED", "0")
            .env("OMP_NUM_THREADS", "1")
            .env("OPENBLAS_NUM_THREADS", "1")
            .env("VECLIB_MAXIMUM_THREADS", "1")
            .env_remove("PYTHONPATH")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| Failure::Unsupported(e.to_string()))?;
        let output = BufReader::new(child.stdout.take().unwrap());
        let mut w = Worker {
            child,
            output,
            started,
            remaining: plan.lessons.len(),
        };
        check(
            w.request::<String>("reopen", plan)? == plan.start,
            "stale checkpoint",
        )?;
        Ok(w)
    }
    fn inspect(&self, w: &mut Worker) -> Result<Observation> {
        let row: Observation = w.request("inspect", ())?;
        if w.remaining == 0 {
            w.child.stdin.take();
            check(
                w.child.wait().map_err(invalid)?.success(),
                "worker exit failure",
            )?;
            self.times
                .borrow_mut()
                .push(w.started.elapsed().as_micros());
        }
        Ok(row)
    }
    fn withhold(&self, w: &mut Worker, t: &str) -> Result<String> {
        w.request("withhold", t)
    }
    fn advance(&self, w: &mut Worker, l: &Lesson) -> Result<Step> {
        w.remaining -= 1;
        w.request("advance", l)
    }
}

fn main() -> Result<()> {
    let [_, script, root, plan_path]: [String; 4] = std::env::args()
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| invalid("usage: compare adapter.py consumer-root plan.json"))?;
    let plan: Plan =
        serde_json::from_slice(&std::fs::read(plan_path).map_err(invalid)?).map_err(invalid)?;
    let adapter = Adapter {
        script,
        root,
        times: RefCell::default(),
    };
    let report = compare(&adapter, &plan)?;
    let value = json!({
        "protocol":"LEARN-ARCH-006/1",
        "plan": plan,
        "comparison":report,
        "wall_us_control_withheld_restored_repeated":adapter.times.into_inner()
    });
    println!("{}", serde_json::to_string_pretty(&value).map_err(invalid)?);
    Ok(())
}

fn check(ok: bool, reason: &str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(invalid(reason))
    }
}
