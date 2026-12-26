"""Ask models on this machine to solve puzzles with and without the server.

  python3 run.py SERVER LOGS --check
  python3 run.py SERVER LOGS --models A,B --seeds 1,2,3 --minutes 25
"""
import argparse
import json
import pathlib
import tempfile
import time

import ollama
import puzzle
import reference
from server import Server

ALONE, TOOLS, GIVEN = "alone", "tools", "given"
# With a graph that is there already, a model only has to use it.
USING = ("graph_observe", "graph_correct", "graph_withdraw", "graph_restore", "graph_suppose",
         "graph_status", "graph_explain")
# After these stages the graph should hold what the puzzle says. A what-if leaves it alone.
RECORDED = (puzzle.FACTS, puzzle.NEWS, puzzle.CORRECTION, puzzle.BACK)
ROUNDS = 10
REQUEST_SECONDS = 180
INTRODUCTION = "You are careful and answer in the form that is asked for."
WITH_TOOLS = (" You have tools that keep a graph of evidence and conclusions. Always use them: put "
              "the rules and the evidence into one graph before you answer the first question, "
              "tell it whatever changes, and read the "
              "answers from it instead of working them out yourself.\n\n")
WITH_GRAPH = (" You have tools that use a graph of evidence and conclusions. The graph is there "
              "already and holds the rules, but no evidence. Always use it: put the evidence into "
              "it before you answer the first question, tell it whatever changes, and read the "
              "answers from it instead of working them out yourself.\n\n"
              + reference.MEANING + "\n\n")


class Late(Exception):
    """The time for the whole measurement is over."""


class Run:
    """One model on one puzzle."""

    def __init__(self, model, mode, think, server, log, deadline):
        self.model, self.think, self.server = model, think, server
        self.log, self.deadline = log, deadline
        system = INTRODUCTION
        if server:
            system += (WITH_GRAPH if mode == GIVEN else WITH_TOOLS) + server.instructions
        self.messages = [{"role": "system", "content": system}]
        tools = server.tools if server else []
        if mode == GIVEN:
            tools = [tool for tool in tools if tool["name"] in USING]
        self.allowed = {tool["name"] for tool in tools}
        self.tools = ollama.as_functions(tools)
        self.note(system=system, tools=[tool["name"] for tool in tools])

    def note(self, **entry):
        self.log.write(json.dumps(entry) + "\n")
        self.log.flush()

    def ask(self, count):
        left = self.deadline - time.monotonic()
        if left <= 0:
            raise Late
        answer = ollama.chat(self.model, self.messages, self.tools, self.think,
                             min(REQUEST_SECONDS, left))
        count["tokens_in"] += answer.get("prompt_eval_count", 0)
        count["tokens_out"] += answer.get("eval_count", 0)
        message = answer["message"]
        self.messages.append(message)
        self.note(message=message, done=answer.get("done_reason"))
        return message

    def use(self, call, count):
        function = call["function"]
        if function["name"] in self.allowed:
            text, is_done = self.server.call(function["name"], function["arguments"])
        else:
            # Only what was offered, whatever the model has seen elsewhere.
            text, is_done = f"no tool {function['name']}", False
        count["calls"] += 1
        count["failed"] += not is_done
        count["used"].append(function["name"])
        self.note(tool=function["name"], is_done=is_done, text=text)
        self.messages.append({"role": "tool", "tool_name": function["name"], "content": text})

    def stage(self, stage):
        count = {"tokens_in": 0, "tokens_out": 0, "calls": 0, "failed": 0, "used": []}
        self.messages.append({"role": "user", "content": stage.text})
        self.note(stage=stage.name, text=stage.text, expected=stage.answer)
        began = time.monotonic()
        text, end = "", "rounds"
        try:
            for _ in range(ROUNDS):
                message = self.ask(count)
                calls = message.get("tool_calls") or []
                if not calls:
                    text, end = message["content"], "answered"
                    break
                for call in calls:
                    self.use(call, count)
        except (TimeoutError, OSError, RuntimeError) as reason:
            if time.monotonic() >= self.deadline:
                raise Late from reason
            end = f"{type(reason).__name__}: {reason}"
        answer = puzzle.read_answer(text)
        if end == "answered" and answer is None:
            end = "no answer in it"
        return {"stage": stage.name, "is_right": puzzle.is_right(stage, answer), "answer": answer,
                "expected": stage.answer, "end": end,
                "seconds": round(time.monotonic() - began, 1), **count}


def play(options, model, mode, seed, deadline):
    results = []
    can = ollama.capabilities(model)
    if mode != ALONE and ollama.TOOLS not in can:
        print(f"{model} cannot call tools", flush=True)
        return results
    think = options.think if ollama.THINKING in can else None
    # A model can be named like a path.
    name = f"{model.replace(':', '-').replace('/', '-')}-{mode}-{seed}.jsonl"
    with tempfile.TemporaryDirectory() as graphs, open(options.logs / name, "w") as log:
        server = Server(options.server, graphs) if mode != ALONE else None
        try:
            player = reference.Player(server) if mode == GIVEN else None
            if player:
                player.create()
            run = Run(model, mode, think, server, log, deadline)
            for stage in puzzle.make(seed):
                result = run.stage(stage)
                if player and stage.name in RECORDED:
                    result["is_graph_right"] = player.verdict() == stage.answer
                results.append({"model": model, "mode": mode, "seed": seed, **result})
                print(json.dumps(results[-1]), flush=True)
        except Late:
            print(f"{name}: out of time", flush=True)
        finally:
            if server:
                server.close()
    return results


def table(results):
    head = ["model", "with", *puzzle.STAGES, "all", "calls", "failed", "in", "out", "seconds"]
    lines = [head, ["---"] * len(head)]
    for model, mode in dict.fromkeys((r["model"], r["mode"]) for r in results):
        mine = [r for r in results if (r["model"], r["mode"]) == (model, mode)]

        def score(rows):
            return f"{sum(r['is_right'] for r in rows)}/{len(rows)}"

        def total(field):
            return str(round(sum(r[field] for r in mine)))

        stages = [score([r for r in mine if r["stage"] == s]) for s in puzzle.STAGES]
        lines.append([model, mode, *stages, score(mine), *(total(f) for f in (
            "calls", "failed", "tokens_in", "tokens_out", "seconds"))])
    return "\n".join(f"| {' | '.join(line)} |" for line in lines)


def check(options):
    """Compare the server's answers with the puzzle's, for every seed."""
    for seed in options.seeds:
        with tempfile.TemporaryDirectory() as graphs:
            server = Server(options.server, graphs)
            try:
                player = reference.Player(server)
                for stage in puzzle.make(seed):
                    answer = player.play(stage)
                    if not puzzle.is_right(stage, answer):
                        raise SystemExit(f"{seed} {stage.name}: {answer}, not {stage.answer}")
            finally:
                server.close()
    print(f"The server agrees on {len(options.seeds)} puzzles.")


def main():
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("server", type=lambda path: str(pathlib.Path(path).resolve()))
    parser.add_argument("logs", type=pathlib.Path)
    parser.add_argument("--check", action="store_true", help="use no model")
    parser.add_argument("--models", type=lambda text: text.split(","), default=[])
    parser.add_argument("--modes", type=lambda text: text.split(","), default=[ALONE, TOOLS])
    parser.add_argument("--seeds", type=lambda text: [int(s) for s in text.split(",")],
                        default=list(range(1, 4)))
    parser.add_argument("--think", choices=["low", "medium", "high"], default="low",
                        help="for models that can think, with and without tools")
    parser.add_argument("--minutes", type=float, default=25)
    options = parser.parse_args()
    if options.check:
        return check(options)
    options.logs.mkdir(parents=True, exist_ok=True)
    deadline = time.monotonic() + options.minutes * 60
    results = []
    try:
        # Puzzle by puzzle, so that running out of time cuts all models alike.
        for seed in options.seeds:
            for model in options.models:
                for mode in options.modes:
                    if time.monotonic() < deadline:
                        results += play(options, model, mode, seed, deadline)
    finally:
        # First, so that a model that cannot be unloaded costs no results.
        (options.logs / "results.json").write_text(json.dumps(results, indent=1))
        for model in options.models:
            try:
                ollama.unload(model)
            except (OSError, RuntimeError) as reason:
                print(f"{model} was not unloaded: {reason}", flush=True)
    print(table(results))


if __name__ == "__main__":
    main()
