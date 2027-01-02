"""INVENT-BIND-017–032, development. The guard on the conditions of the first run and on stray
tokens, beside the unguarded binder, with each prediction of GUARD-PROTOCOL.md checked.

Run after experiment.py, on its models. The binder's models are not fitted again: each is copied
to a fork, and the guard finds its frames there.
"""
from collections import Counter
from pathlib import Path
import hashlib, json, os, shutil, subprocess, sys

from fixtures import make, tokens
from stray import with_stray_tokens

WORK = Path(os.environ['WORK'])
GUARD = os.environ['GUARD']
BATCH = 32
# The first stage's held streams, for words and for arithmetic.
HELD_SEED = {False: 38003, True: 38103}
HELD = 64
CONSTRUCTIONS = 4
VARIANTS = ('clean', 'long', 'decoy', 'double', 'alias', 'novel', 'splice')
STRAY_COUNTS = (1, 3)
ARMS = ('plain', 'guarded')

models = json.loads((WORK / 'models.json').read_text())
names = {v: k for k, v in tokens.items()}


def ask(name, op, **args):
    out = subprocess.check_output([GUARD, WORK / 'library', WORK / name],
                                  input=json.dumps(dict(op=op, **args)).encode())
    reply = json.loads(out)
    assert reply['ok'], str(reply)[:200]
    return reply


def framed(name):
    """Fork a model of the binder and let the guard find its frames there."""
    fork = name + '-guard'
    shutil.copyfile(WORK / name, WORK / fork)
    reply = ask(fork, 'frame', parent=models[name]['pin'])
    assert ask(fork, 'read', pin=reply['pin']) == reply
    return fork, reply


def assess(fork, pin, stories):
    """Answers, episodes and reasons of both arms on the same rows."""
    tally = {arm: Counter() for arm in ARMS}
    answers = {arm: [] for arm in ARMS}
    for start in range(0, len(stories), BATCH):
        batch = stories[start:start + BATCH]
        rows = [dict(seq=s['seq'], query=q) for s in batch for q, _ in s['obs']]
        it = iter(ask(fork, 'audit', pin=pin, rows=rows)['rows'])
        for s in batch:
            pred = [next(it) for _ in s['obs']]
            want = [y for _, y in s['obs']]
            for arm in ARMS:
                got = [p['plain' if arm == 'plain' else 'answer'] for p in pred]
                t = tally[arm]
                t['episodes'] += 1
                t['answers'] += len(want)
                t['exact_episodes'] += got == want
                t['episodes_with_wrong'] += any(u is not None and u != v for u, v in zip(got, want))
                t['episodes_abstained'] += all(u is None for u in got)
                t['right'] += sum(u == v for u, v in zip(got, want))
                t['wrong'] += sum(u is not None and u != v for u, v in zip(got, want))
                t['abstained'] += sum(u is None for u in got)
                t['nonzero'] += sum(v != 0 for v in want)
                t['nonzero_right'] += sum(u == v and v != 0 for u, v in zip(got, want))
                answers[arm].append(got)
            tally['guarded'].update('refused_' + p['reason'] for p in pred
                                    if p['answer'] is None and p['plain'] is not None)
        assert next(it, None) is None
    out = {arm: dict(tally[arm]) for arm in ARMS}
    out['same_answers'] = answers['plain'] == answers['guarded']
    out['hash'] = hashlib.sha256(json.dumps(answers['guarded']).encode()).hexdigest()
    return out


# What the protocol predicts of the guarded arm, each as a test of one condition's result.
def unchanged_and_exact(r):
    return r['same_answers'] and r['guarded']['exact_episodes'] == r['guarded']['episodes']


def silent(r):
    return r['guarded']['wrong'] == 0 and r['guarded']['abstained'] == r['guarded']['answers']


def fewer_not_none(r):
    return 0 < r['guarded']['wrong'] < r['plain']['wrong']


def unchanged(r):
    return r['same_answers']


def abstains_as_today(r):
    return r['guarded']['wrong'] == 0 and r['guarded']['exact_episodes'] == 0


PREDICTED = {
    'words': unchanged_and_exact, 'words_clean': unchanged_and_exact,
    'words_long': unchanged_and_exact, 'words_decoy': unchanged_and_exact,
    'words_retaught': unchanged_and_exact,
    'words_alias': silent, 'words_alternate': silent, 'words_withheld2': silent,
    'words_novel': silent, 'words_stray_1': fewer_not_none,
    'words_silent_reversal': unchanged,
    'words_double': abstains_as_today, 'words_splice': abstains_as_today,
}

frames, results = {}, {}
for math in (False, True):
    key = 'math' if math else 'words'
    seed = HELD_SEED[math]
    held = make(seed, HELD, math)
    reversed_held = make(seed, HELD, math, reverse=True)
    fork, model = framed(key)
    again, retaught = framed(key + '-reversed')
    frames[key], frames[key + '-reversed'] = model, retaught
    conditions = {key: (fork, model, held),
                  key + '_silent_reversal': (fork, model, reversed_held),
                  key + '_retaught': (again, retaught, reversed_held)}
    for variant in VARIANTS + (() if math else ('alternate',)):
        conditions[f'{key}_{variant}'] = (fork, model, make(seed, HELD, math, variant))
    for count in STRAY_COUNTS:
        conditions[f'{key}_stray_{count}'] = (fork, model, with_stray_tokens(held, count))
    if not math:
        for f in range(CONSTRUCTIONS):
            name = f'omit{f}'
            omitted, frames[name] = framed(name)
            conditions[f'words_withheld{f}'] = (
                omitted, frames[name], [s for s in held if s['f'] == f])
    for tag, (name, m, stories) in conditions.items():
        results[tag] = assess(name, m['pin'], stories)
        if math:
            PREDICTED[tag] = silent

checks = {tag: bool(test(results[tag])) for tag, test in PREDICTED.items()}
shown = {name: [dict(anchor=names.get(f['anchor'], f['anchor']),
                     frame=[names.get(t, t) for t in f['members']], gaps=f['gaps'])
                for f in m['frames']] for name, m in frames.items()}
report = dict(frames=shown, pins={k: m['pin'] for k, m in frames.items()},
              results=results, predictions=checks)
(WORK / 'guard.json').write_text(json.dumps(report, indent=2, sort_keys=True) + '\n')
for name in ('words', 'math', 'omit2'):
    for f in shown[name]:
        print(f"{name:6} {f['anchor']:9} {' '.join(map(str, f['frame']))}  gaps {f['gaps']}")
for tag, r in results.items():
    p, g = r['plain'], r['guarded']
    mark = {True: 'as predicted', False: 'PREDICTION FAILED', None: ''}[checks.get(tag)]
    print(f"{tag:24} plain exact {p['exact_episodes']:3}/{p['episodes']:3} wrong {p['wrong']:4} | "
          f"guarded exact {g['exact_episodes']:3} wrong {g['wrong']:4} "
          f"abstained {g['abstained']:4}/{g['answers']:4}  {mark}")
sys.exit(0 if all(checks.values()) else 1)
