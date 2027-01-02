"""The noise condition that PROTOCOL.md names and the first run never generated.

Run after experiment.py, on its unguarded models. The protocol does not say what noise is, so two
readings are defined here, after the first results were seen. Both are post hoc.

  stream    Held episodes of the first stage, with tokens that were never taught put in at random
            places. Audited on the frozen `words` and `math` models, which are not fitted again.
  teaching  The teaching and review of the first stage, with one wrong answer in some episodes.
            New models are fitted from it and audited on the clean held episodes.
"""
from collections import Counter
from pathlib import Path
import copy, hashlib, json, os, random, subprocess

from fixtures import make

WORK = Path(os.environ['WORK'])
BIND = os.environ['BIND']
SOURCE = 'f1e83aa7b9e8f6f60b2516fdd6bf789c41ddab1a3cc2c8b870239a1bf3857dc9'
LIMIT = 2_000_000
BATCH = 32
# The first stage's streams: teaching, review and held, for words and for arithmetic.
SEEDS = {False: (38001, 38002, 38003), True: (38101, 38102, 38103)}
TEACH, REVIEW, HELD = 16, 8, 64
# A new stream, used only for where noise goes and which answers are wrong.
NOISE_SEED = 38301
# Unfamiliar tokens sit above an episode's own values and above those of the `novel` variant.
UNFAMILIAR = 600
STREAM_COUNTS = (1, 3)
# Wrong answers in teaching: in one episode of one construction, in one of each construction,
# and in a quarter of all episodes.
TEACHING_LEVELS = ('one', 'each', 'quarter')
QUARTER = 4

models = json.loads((WORK / 'models.json').read_text())


def ask(name, op, **args):
    out = subprocess.check_output([BIND, WORK / 'library', WORK / name],
                                  input=json.dumps(dict(op=op, **args)).encode())
    reply = json.loads(out)
    assert reply['ok'], str(reply)[:200]
    return reply


def with_stream_noise(stories, count):
    """Put `count` tokens nobody taught at random places of each sequence."""
    out = []
    for s in stories:
        r = random.Random(NOISE_SEED * 10**9 + s['id'] * 10 + count)
        seq = list(s['seq'])
        for j in range(count):
            seq.insert(r.randrange(len(seq) + 1), s['id'] * 100 + UNFAMILIAR + j)
        out.append(dict(s, seq=seq))
    return out


def with_wrong_answers(stories, level):
    """Change one answer in the chosen episodes. Which ones, per level, is fixed by position."""
    out = copy.deepcopy(stories)
    frames = sorted({s['f'] for s in out})
    for s in out:
        first = s is next(x for x in out if x['f'] == s['f'])
        chosen = {'one': first and s['f'] == frames[0], 'each': first,
                  'quarter': out.index(s) % QUARTER == 0}[level]
        if not chosen:
            continue
        r = random.Random(NOISE_SEED * 10**9 + s['id'])
        k = r.randrange(len(s['obs']))
        s['obs'][k][1] += 1
        s['wrong'] = True
    return out


def fit(name, train, review):
    def wire(s):
        return {k: s[k] for k in ('id', 'seq', 'obs')}
    path = WORK / name
    if path.exists():
        path.unlink()
    reply = ask(name, 'fit', source=SOURCE, fit=[wire(s) for s in train],
                check=[wire(s) for s in review], raw=False, limit=LIMIT)
    assert ask(name, 'read', pin=reply['pin']) == reply
    return reply


def assess(name, pin, stories):
    hist, answers = Counter(), []
    for start in range(0, len(stories), BATCH):
        batch = stories[start:start + BATCH]
        rows = [dict(seq=s['seq'], query=q) for s in batch for q, _ in s['obs']]
        it = iter(ask(name, 'audit', pin=pin, rows=rows)['rows'])
        for s in batch:
            pred = [next(it) for _ in s['obs']]
            want = [y for _, y in s['obs']]
            got = [p['answer'] for p in pred]
            hist['episodes'] += 1
            hist['exact'] += got == want
            hist['any_error'] += any(u is not None and u != v for u, v in zip(got, want))
            hist['fully_abstained'] += all(u is None for u in got)
            hist['wrong'] += sum(u is not None and u != v for u, v in zip(got, want))
            hist['nonzero'] += sum(v != 0 for v in want)
            hist['nonzero_recovered'] += sum(u == v and v != 0 for u, v in zip(got, want))
            hist.update(p['reason'] for p in pred)
            answers.append(got)
        assert next(it, None) is None
    return dict(hist, hash=hashlib.sha256(json.dumps(answers).encode()).hexdigest())


report = dict(definition=__doc__, stream={}, teaching={})
for math in (False, True):
    key = 'math' if math else 'words'
    teach_seed, review_seed, held_seed = SEEDS[math]
    held = make(held_seed, HELD, math)
    for count in STREAM_COUNTS:
        report['stream'][f'{key}_{count}'] = assess(
            key, models[key]['pin'], with_stream_noise(held, count))
    train, review = make(teach_seed, TEACH, math), make(review_seed, REVIEW, math)
    for where in ('teaching', 'review'):
        for level in TEACHING_LEVELS:
            noisy_train = with_wrong_answers(train, level) if where == 'teaching' else train
            noisy_review = with_wrong_answers(review, level) if where == 'review' else review
            name = f'noise-{key}-{where}-{level}'
            m = fit(name, noisy_train, noisy_review)
            report['teaching'][f'{key}_{where}_{level}'] = dict(
                wrong_episodes=sum(s.get('wrong', False) for s in noisy_train + noisy_review),
                matches=m['matches'], passed=m['passed'], clean=models[key]['passed'],
                trials=m['work']['trials'], visits=m['work']['visits'],
                held=assess(name, m['pin'], held))
(WORK / 'noise.json').write_text(json.dumps(report, indent=2, sort_keys=True) + '\n')
for part in ('stream', 'teaching'):
    for tag, v in report[part].items():
        h = v if part == 'stream' else v['held']
        head = '' if part == 'stream' else f"fit {v['matches']}/{v['passed']} of {v['clean']} "
        print(f"{tag:28} {head}exact {h['exact']}/{h['episodes']} wrong {h['wrong']} "
              f"abstained {h['fully_abstained']}")
