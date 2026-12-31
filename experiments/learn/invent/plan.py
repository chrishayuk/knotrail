"""BENCH-060 optional singleton planning control, independent of the greedy worker."""

from functools import lru_cache
import json
import sys


def decide(data):
    if not isinstance(data, dict) or set(data) - {
        "rows",
        "costs",
        "budget",
        "observations",
        "depth",
        "fallback",
    }:
        raise ValueError("Unexpected request field")
    rows = data["rows"]
    costs = data["costs"]
    budget = data["budget"]
    depth = data.get("depth", 2)
    fallback = data.get("fallback", "stop")
    if depth != "exact" and (type(depth) is not int or depth not in (1, 2, 3)):
        raise ValueError("Depth must be 1, 2, 3 or exact")
    if fallback not in ("stop", "split") or type(budget) is not int or budget < 0:
        raise ValueError("Bad fallback or budget")
    if not 1 <= len(rows) <= 256 or not 1 <= len(costs) <= 256:
        raise ValueError("Use 1..256 rows and probes")
    if any(type(c) is not int or c < 0 for c in costs) or any(
        len(r) != len(costs) or any(type(y) is not int for y in r) for r in rows
    ):
        raise ValueError("Expected integer rows and nonnegative integer costs")
    ids = (1 << len(rows)) - 1
    cols = []
    for col in zip(*rows, strict=True):
        groups = {}
        for h, y in enumerate(col):
            groups[y] = groups.get(y, 0) | (1 << h)
        cols.append(groups)
    for q, y in data["observations"]:
        if type(q) is not int or not 0 <= q < len(costs) or type(y) is not int:
            raise ValueError("Bad observation")
        ids &= cols[q].get(y, 0)
    choices = []
    calls = 0

    def children(group, b):
        for q, c in enumerate(costs):
            if not 0 < c <= b:
                continue
            parts = [m & group for m in cols[q].values() if m & group]
            if len(parts) > 1:
                yield q, c, parts

    @lru_cache(maxsize=None)
    def plan(group, b, d):
        nonlocal calls
        calls += 1
        if calls > 100000:
            raise ValueError("State limit exceeded")
        n = group.bit_count()
        if n < 2 or not d or not b:
            return n if n == 1 else 0, 0, None
        best = (0, 0, None)
        for q, c, parts in children(group, b):
            branch = [plan(m, b - c, d - 1 if d > 0 else d) for m in parts]
            wins = sum(x[0] for x in branch)
            spend = c * n + sum(x[1] for x in branch)
            if group == ids:
                choices.append(
                    dict(
                        q=q,
                        success=wins,
                        cost_sum=spend,
                        separated=(n * n - sum(m.bit_count() ** 2 for m in parts)) // 2,
                    )
                )
            if wins > best[0] or (wins == best[0] and spend < best[1]):
                best = (wins, spend, q)
        return best

    try:
        success, total, q = plan(ids, budget, -1 if depth == "exact" else depth)
    finally:
        plan.cache_clear()
    n = ids.bit_count()
    recommended = q
    reason = "plan"
    if n < 2:
        reason = "identified" if n else "contradiction"
    elif q is None:
        reason = (
            "unreachable"
            if choices
            else (
                "budget"
                if next(children(ids, sum(costs)), None)
                else "no_distinguishing_probe"
            )
        )
        if fallback == "split" and choices:
            best = None
            for a in choices:
                i = a["q"]
                s = a["separated"]
                c = costs[i]
                if (
                    best is None
                    or s * best[1] > best[0] * c
                    or (s * best[1] == best[0] * c and c < best[1])
                ):
                    best = s, c, i
            recommended = best[2]
            reason = "fallback_split"
    return dict(
        ok=True,
        depth=depth,
        survivors=[h for h in range(len(rows)) if ids >> h & 1],
        next=recommended,
        reason=reason,
        plan_next=q,
        success=success,
        cost_sum=total,
        choices=choices,
        states=calls,
    )


if __name__ == "__main__":
    for line in sys.stdin:
        try:
            reply = decide(json.loads(line))
        except (ValueError, KeyError, TypeError, RecursionError) as e:
            reply = dict(ok=False, error=str(e))
        print(json.dumps(reply), flush=True)
