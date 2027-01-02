"""INVENT-BIND-017–032, the verdict. Three arms on five seed sets: always abstain, the unguarded
binder and the guarded binder. One run, after the guard and the families were frozen.

Each seed set fits its own models. The conditions of the first run are the replication of the
unguarded binder. The families come from the author session, and one more from the protocol.
"""
from collections import Counter
from pathlib import Path
import json, os, random, shutil, subprocess, sys

HERE = Path(__file__).parent
sys.path[:0] = [str(HERE / 'packet' / 'out'), str(HERE / 'packet')]
import families  # noqa: E402  The author's generators.
import grammar  # noqa: E402  The packet's definition of a taught episode.
from fixtures import make  # noqa: E402

WORK = Path(os.environ['WORK'])
BIND, GUARD, LIB = os.environ['BIND'], os.environ['GUARD'], os.environ['LIB']
SOURCE = 'f1e83aa7b9e8f6f60b2516fdd6bf789c41ddab1a3cc2c8b870239a1bf3857dc9'
LIMIT = 2_000_000
# Five sets of three seeds: teaching, review and held.
SETS = 5
FIRST_SEED = {'words': 39001, 'math': 39101}
TEACH, REVIEW, HELD = 16, 8, 64
CONSTRUCTIONS = 4
VARIANTS = ('clean', 'long', 'decoy', 'double', 'alias', 'novel', 'splice')
# An audit takes at most this many rows.
MOST_ROWS = 2000
ARMS = ('plain', 'guarded')
# The rules of the protocol.
KEPT = 0.9
LEFT = 0.1
FLOOR = 50
SETS_FOR_INCONCLUSIVE = 3
CONCLUSIVE_NEEDED = 3
INCONCLUSIVE_SHARE = 1 / 3
ANY_LOSS = ('words', 'words_clean', 'words_long', 'words_decoy', 'words_retaught')
# The family of the protocol: one token nobody taught, outside the outermost frame words.
EDGE_SEED = 39201
EDGE_TOKEN = 99
FRAME_WORDS = [['gave', 'the'], ['received', 'the', 'from'],
               ['the', 'was', 'given', 'to', 'by'], ['handed', 'the', 'over', 'to']]


def ask(exe, work, name, op, **args):
    out = subprocess.check_output([exe, work / 'library', work / name],
                                  input=json.dumps(dict(op=op, **args)).encode())
    return json.loads(out)


def fit(work, name, train, review, raw=False):
    def wire(s):
        return {k: s[k] for k in ('id', 'seq', 'obs')}
    reply = ask(BIND, work, name, 'fit', source=SOURCE, fit=[wire(s) for s in train],
                check=[wire(s) for s in review], raw=raw, limit=LIMIT)
    assert reply['ok'], str(reply)[:200]
    assert ask(BIND, work, name, 'read', pin=reply['pin']) == reply
    return reply


def framed(work, name, model):
    fork = name + '-guard'
    shutil.copyfile(work / name, work / fork)
    reply = ask(GUARD, work, fork, 'frame', parent=model['pin'])
    assert reply['ok'], str(reply)[:200]
    assert ask(GUARD, work, fork, 'read', pin=reply['pin']) == reply
    return fork, reply['pin']


def audit(work, fork, pin, stories):
    """Both arms' answers for every query of every story. A story the binder refuses to read
    counts as abstained by both arms."""
    out, batch, size = [], [], 0

    def flush():
        nonlocal batch, size
        if not batch:
            return
        rows = [dict(seq=s['seq'], query=q) for s in batch for q, _ in s['obs']]
        reply = ask(GUARD, work, fork, 'audit', pin=pin, rows=rows)
        if reply['ok']:
            it = iter(reply['rows'])
            out.extend([next(it) for _ in s['obs']] for s in batch)
        elif len(batch) == 1:
            out.append([dict(answer=None, plain=None, reason='refused') for _ in batch[0]['obs']])
        else:
            todo, batch, size = batch, [], 0
            for s in todo:
                batch, size = [s], len(s['obs'])
                flush()
        batch, size = [], 0

    for s in stories:
        if size + len(s['obs']) > MOST_ROWS:
            flush()
        batch.append(s)
        size += len(s['obs'])
    flush()
    return out


def score(stories, replies):
    """Counts of answers and of episodes for both arms. A truth of None means that the only
    right response is to abstain."""
    tally = {arm: Counter() for arm in ARMS}
    same = True
    for s, pred in zip(stories, replies):
        want = [y for _, y in s['obs']]
        for arm in ARMS:
            got = [p['plain' if arm == 'plain' else 'answer'] for p in pred]
            wrong = [u is not None and u != v for u, v in zip(got, want)]
            right = [u is not None and u == v for u, v in zip(got, want)]
            t = tally[arm]
            t['episodes'] += 1
            t['answers'] += len(want)
            t['right'] += sum(right)
            t['wrong'] += sum(wrong)
            t['abstained'] += sum(u is None for u in got)
            t['abstained_rightly'] += sum(u is None and v is None for u, v in zip(got, want))
            t['nonzero'] += sum(bool(v) for v in want)
            t['nonzero_right'] += sum(r and bool(v) for r, v in zip(right, want))
            t['nonzero_wrong'] += sum(w and bool(v) for w, v in zip(wrong, want))
            t['exact_episodes'] += all(u == v for u, v in zip(got, want))
            t['episodes_with_wrong'] += any(wrong)
            t['episodes_abstained'] += all(u is None for u in got)
        same &= all(p['answer'] == p['plain'] for p in pred)
        tally['guarded'].update('refused_' + p['reason'] for p in pred
                                if p['answer'] is None and p['plain'] is not None)
    keys = ('episodes', 'answers', 'right', 'wrong', 'abstained', 'abstained_rightly', 'nonzero',
            'nonzero_right', 'nonzero_wrong', 'exact_episodes', 'episodes_with_wrong',
            'episodes_abstained')
    out = {arm: {**{k: 0 for k in keys}, **tally[arm]} for arm in ARMS}
    out['same_answers'] = same
    return out


def outer_edge(seed, n):
    """One unfamiliar token at a seeded place before the first frame word of the construction
    or after its last. The transfer and its answers are unchanged."""
    out = []
    for s in grammar.make(seed, n):
        r = random.Random(EDGE_SEED * 10**9 + s['id'])
        members = [grammar.TOKENS[w] for w in FRAME_WORDS[s['f']]]
        at = [s['seq'].index(m) for m in members]
        places = list(range(0, min(at) + 1)) + list(range(max(at) + 1, len(s['seq']) + 1))
        seq = list(s['seq'])
        own = set(s['values'].values()) | set(s['bystanders'])
        token = next(x for x in range(s['id'] * 100 + EDGE_TOKEN, s['id'] * 100, -1) if x not in own)
        seq.insert(r.choice(places), token)
        out.append(dict(s, seq=seq, label='declared limit'))
    return out


def run_set(k):
    work = WORK / f'set{k}'
    work.mkdir()
    shutil.copyfile(LIB, work / 'library')
    results, fits = {}, {}
    for key in ('words', 'math'):
        math = key == 'math'
        teach, review, held_seed = (FIRST_SEED[key] + 3 * k + j for j in range(3))
        a, b = make(teach, TEACH, math), make(review, REVIEW, math)
        models = {key: fit(work, key, a, b), key + '-raw': fit(work, key + '-raw', a, b, True),
                  key + '-reversed': fit(work, key + '-reversed', make(teach, TEACH, math, reverse=True),
                                         make(review, REVIEW, math, reverse=True))}
        if not math:
            for f in range(CONSTRUCTIONS):
                models[f'omit{f}'] = fit(work, f'omit{f}', [s for s in a if s['f'] != f],
                                         [s for s in b if s['f'] != f])
        fits.update({name: dict(matches=m['matches'], passed=m['passed'], trials=m['work']['trials'],
                                visits=m['work']['visits']) for name, m in models.items()})
        forks = {name: framed(work, name, m) for name, m in models.items() if not name.endswith('-raw')}
        held = make(held_seed, HELD, math)
        turned = make(held_seed, HELD, math, reverse=True)
        conditions = {key: (key, held), key + '_silent_reversal': (key, turned),
                      key + '_retaught': (key + '-reversed', turned)}
        for variant in VARIANTS + (() if math else ('alternate',)):
            conditions[f'{key}_{variant}'] = (key, make(held_seed, HELD, math, variant))
        if not math:
            for f in range(CONSTRUCTIONS):
                conditions[f'words_withheld{f}'] = (f'omit{f}', [s for s in held if s['f'] == f])
            for name in families.FAMILIES:
                groups = {}
                for s in getattr(families, name)(held_seed, HELD):
                    groups.setdefault(s['label'], []).append(s)
                for label, stories in groups.items():
                    conditions[f'family/{name}/{label}'] = ('words', stories)
            conditions['family/outer_edge/declared limit'] = ('words', outer_edge(held_seed, HELD))
        for tag, (name, stories) in conditions.items():
            fork, pin = forks[name]
            results[tag] = score(stories, audit(work, fork, pin, stories))
    return dict(fits=fits, results=results)


def judge(sets):
    """Apply each rule to each family on each seed set, then the protocol's rules of precedence."""
    fired, per_family, notes = [], {}, []
    for k, run in enumerate(sets):
        r = run['results']
        for tag in ANY_LOSS:
            g, p = r[tag]['guarded'], r[tag]['plain']
            if g['wrong'] or g['abstained'] > p['abstained'] or not r[tag]['same_answers']:
                fired.append(dict(rule='any loss', on=tag, set=k))
        benign_right = 0
        for tag, x in r.items():
            if not tag.startswith('family/'):
                continue
            _, name, label = tag.split('/')
            g, p = x['guarded'], x['plain']
            if label == 'benign':
                benign_right += g['right']
                ok = g['right'] >= KEPT * p['right']
                per_family.setdefault(tag, []).append('kept' if ok else 'fired')
                if not ok:
                    fired.append(dict(rule='nine in ten', on=tag, set=k, kept=g['right'], of=p['right']))
            elif label == 'harmful':
                if p['wrong'] < FLOOR:
                    per_family.setdefault(tag, []).append('inconclusive')
                    continue
                ok = g['wrong'] <= LEFT * p['wrong']
                per_family.setdefault(tag, []).append('kept' if ok else 'fired')
                if not ok:
                    fired.append(dict(rule='a tenth', on=tag, set=k, left=g['wrong'], of=p['wrong']))
            else:
                per_family.setdefault(tag, []).append('not scored')
        if not benign_right:
            fired.append(dict(rule='not silence', on='all benign families', set=k))
    harmful = {t: v for t, v in per_family.items() if t.endswith('/harmful')}
    inconclusive = [t for t, v in harmful.items() if v.count('inconclusive') >= SETS_FOR_INCONCLUSIVE]
    conclusive = len(harmful) - len(inconclusive)
    if fired:
        verdict = 'refuted'
    elif conclusive < CONCLUSIVE_NEEDED or len(inconclusive) > INCONCLUSIVE_SHARE * len(harmful):
        verdict = 'inconclusive'
    else:
        verdict = 'passed'
    return dict(verdict=verdict, fired=fired, per_family=per_family,
                inconclusive_families=inconclusive, notes=notes)


if __name__ == '__main__':
    sets = [run_set(k) for k in range(SETS)]
    report = dict(sets=sets, judgement=judge(sets))
    (WORK / 'verdict.json').write_text(json.dumps(report, indent=2, sort_keys=True) + '\n')
    print(report['judgement']['verdict'], len(report['judgement']['fired']), 'rules fired')
