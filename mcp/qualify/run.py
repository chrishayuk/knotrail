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
from reference import Player
from server import Server

TOOLS, ALONE = "tools", "alone"
ROUNDS = 10
REQUEST_SECONDS = 180
INTRODUCTION = "You are careful and answer in the form that is asked for."
WITH_TOOLS = (" You have tools that keep a graph of evidence and conclusions. Always use them: put "
              "the rules and the evidence into one graph before you answer the first question, "
              "tell it whatever changes, and read the "
              "answers from it instead of working them out yourself.\n\n")


class Late(Exception):
    """The time for the whole measurement is over."""


class Run:
    """One model on one puzzle."""

    def __init__(self, model, think, server, log, deadline):
        self.model, self.think, self.server = model, think, server
        self.log, self.deadline = log, deadline
        system = INTRODUCTION
        if server:
            system += WITH_TOOLS + server.instructions
        self.messages = [{"role": "system", "content": system}]
        self.tools = ollama.as_functions(server.tools) if server else None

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
        text, is_done = self.server.call(function["name"], function["arguments"])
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
    if mode == TOOLS and ollama.TOOLS not in can:
        print(f"{model} cannot call tools", flush=True)
        return results
    think = options.think if ollama.THINKING in can else None
    name = f"{model.replace(':', '-')}-{mode}-{seed}.jsonl"
    with tempfile.TemporaryDirectory() as graphs, open(options.logs / name, "w") as log:
        server = Server(options.server, graphs) if mode == TOOLS else None
        try:
            run = Run(model, think, server, log, deadline)
            for stage in puzzle.make(seed):
                result = run.stage(stage)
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
                player = Player(server)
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
        for model in options.models:
            ollama.unload(model)
        (options.logs / "results.json").write_text(json.dumps(results, indent=1))
    print(table(results))


if __name__ == "__main__":
    main()
