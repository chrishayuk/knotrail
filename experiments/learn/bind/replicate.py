"""The rest of the first run on the five seed sets of the verdict, unguarded: the cuts, the
ambiguous pair and the transfer to a second task. Also two questions the verdict left open:
the one arithmetic splice episode that came out exact, and what separates an extra token at
the outer edge from a decoy.
"""
from collections import Counter
import json
import os
import random
import shutil

import verdict as v
from fixtures import make, tokens

CHILD = os.environ['CHILD']
# Streams of their own: the ambiguous pair, and the second task's teaching, review and new rows.
AMBIGUOUS_SEED = 39401
SECOND_TASK_SEED = 39301
# The ambiguous pair, as in challenge.py: a value on each side of one anchor, doubled.
APART = 4
TEACHING, REVIEWING, NEW_ROWS = 16, 8, 64
SECOND_TEACH, SECOND_REVIEW = 4, 2
BATCH = 32


def plain(work, name, pin, stories, **opts):
    """The unguarded binder's answers, scored."""
    replies = []
    for start in range(0, len(stories), BATCH):
        batch = stories[start:start + BATCH]
        rows = [dict(seq=s['seq'], query=q) for s in batch for q, _ in s['obs']]
        reply = v.ask(v.BIND, work, name, 'audit', pin=pin, rows=rows, **opts)
        assert reply['ok'], str(reply)[:200]
        it = iter(reply['rows'])
        replies.extend([dict(answer=r['answer'], plain=r['answer'], reason=r['reason'])
                        for r in (next(it) for _ in s['obs'])] for s in batch)
    scored = v.score(stories, replies)['plain']
    return scored, [[p['answer'] for p in r] for r in replies]


def cuts(work, key, model, held):
    """Cut one read, then the acquired subtraction, then restore."""
    whole, answers = plain(work, key, model['pin'], held)
    read = next(a['reads'][0] for a in model['alternatives'] if a['ok'])
    one, _ = plain(work, key, model['pin'], held, cut=read)
    source, _ = plain(work, key, model['pin'], held, cut=model['defs'][1])
    _, again = plain(work, key, model['pin'], held)
    return dict(whole=whole, read_cut=one, source_cut=source, restored=again == answers)


def ambiguous(work, k):
    """Teaching that cannot tell two calculations apart, a pool with one row that can, and one
    label for that row in each of the two possible worlds."""
    r = random.Random(AMBIGUOUS_SEED + k)
    anchor = r.randrange(2, 90)

    def sample(i, left, right):
        base = 1000 * i + r.randrange(100, 900)
        return dict(id=i, seq=[base + left, base, anchor, base + APART, base + APART + right],
                    obs=[[[], left - APART]])

    def fit(name, teach, **opts):
        args = dict(source=v.SOURCE, fit=teach, check=review, limit=v.LIMIT)
        args.update(opts)
        return v.ask(v.BIND, work, name, 'fit', **args)

    def rows(data):
        return [dict(seq=s['seq'], query=[]) for s in data]

    teach = [sample(i, 0, 0) for i in range(1, TEACHING + 1)]
    review = [sample(i, 0, 0) for i in range(TEACHING + 1, TEACHING + REVIEWING + 1)]
    twins = fit('twins', teach)
    left, right = r.sample(range(1, 10), 2)
    contrasts = [(0, 0), (0, r.randrange(1, 10)), (r.randrange(1, 10), 0), (left, right)]
    r.shuffle(contrasts)
    pool = [sample(30 + i, a, b) for i, (a, b) in enumerate(contrasts)]
    quote = v.ask(v.BIND, work, 'twins', 'audit', pin=twins['pin'], rows=rows(pool))
    out = dict(matches=twins['matches'], passed=twins['passed'],
               reasons=[quote['rows'][i]['reason'] for i in sorted(range(4), key=lambda i: contrasts[i] != (0, 0))],
               pairs=sorted(row['pairs'] for row in quote['rows']),
               probe_is_full_contrast=quote['probe'] == contrasts.index((left, right)), worlds=[])
    for world in (0, 1):
        def label(s):
            return s['seq'][world] - s['seq'][3 + world]
        taught = dict(pool[quote['probe']], obs=[[[], label(pool[quote['probe']])]])
        fresh = [sample(i, r.randrange(5, 12), r.randrange(1, 4)) for i in range(100, 100 + NEW_ROWS)]
        m = fit(f'world{world}', teach + [taught])
        z = v.ask(v.BIND, work, f'world{world}', 'audit', pin=m['pin'], rows=rows(fresh))
        out['worlds'].append(dict(rules_left=m['passed'],
                                  right=sum(a['answer'] == label(s) for a, s in zip(z['rows'], fresh))))
    out['refused'] = dict(
        overlap=not fit('overlap', teach, check=teach)['ok'],
        limit=not fit('limit', teach, limit=1)['ok'],
        label=not v.ask(v.BIND, work, 'twins', 'audit', pin=twins['pin'], rows=rows(pool), labels=[1])['ok'],
        cut=not v.ask(v.BIND, work, 'twins', 'audit', pin=twins['pin'], rows=rows(pool), cut=999999)['ok'],
        pin=not v.ask(v.BIND, work, 'twins', 'audit', pin='00' * 32, rows=rows(pool))['ok'],
        no_file_left=not (work / 'overlap').exists() and not (work / 'limit').exists())
    return out


def second_task(work, k, model, teach_seed):
    """A new task on a fork of the words model: is the second queried entity the one that now
    holds the first."""
    shutil.copyfile(work / 'words', work / 'fork')
    first = SECOND_TASK_SEED + 3 * k

    def ask(op, child=True, **args):
        return v.ask(CHILD if child else v.BIND, work, 'fork', op, **args)

    def new(seed, n, variant='normal'):
        return [dict(id=s['id'], seq=s['seq'], obs=[[[q, p], int(y == 1)] for (p, q), y in s['obs']])
                for s in make(seed, n, variant=variant)]

    teach, review = new(first, SECOND_TEACH), new(first + 1, SECOND_REVIEW)
    out = dict(
        denied=not ask('fit', permit_research_reuse=False, parent=model['pin'], fit=teach, check=review)['ok'],
        overlap=not ask('fit', permit_research_reuse=True, parent=model['pin'],
                        fit=new(teach_seed, SECOND_TEACH), check=review)['ok'])
    z = ask('fit', permit_research_reuse=True, parent=model['pin'], fit=teach, check=review)
    assert z['ok'] and z == ask('read', pin=z['pin'])
    out.update(trials=z['trials'], programs=len(z['programs']))

    def score(stories, **opts):
        tally = Counter(right=0, wrong=0, missing=0)
        for start in range(0, len(stories), BATCH):
            batch = stories[start:start + BATCH]
            rows = [dict(seq=s['seq'], query=q) for s in batch for q, _ in s['obs']]
            it = iter(ask('audit', pin=z['pin'], rows=rows, **opts)['answers'])
            for s in batch:
                for _, y in s['obs']:
                    got = next(it)
                    tally['missing' if got is None else 'right' if got == y else 'wrong'] += 1
        return dict(tally)

    fresh = new(first + 2, NEW_ROWS)
    out['new'] = score(fresh)
    out['new_token'] = score(new(first + 2, NEW_ROWS, 'novel'))
    out['grant_cut'] = score(fresh, cut=z['scope'])
    out['read_cut'] = score(fresh, cut=model['alternatives'][0]['reads'][0])
    out['subtraction_cut'] = score(fresh, cut=model['defs'][1])
    out['restored'] = score(fresh) == out['new']
    out['parent_unchanged'] = ask('read', child=False, pin=model['pin']) == model
    return out


def exact_splices(work, model, held_seed):
    """Arithmetic splice episodes that the binder answers exactly, and why."""
    found = []
    for s in make(held_seed, v.HELD, True, 'splice'):
        reply = v.ask(v.BIND, work, 'math', 'audit', pin=model['pin'], rows=[dict(seq=s['seq'], query=[])])
        row = reply['rows'][0]
        if row['answer'] == s['obs'][0][1]:
            found.append(dict(id=s['id'], seq=s['seq'], answer=row['answer'],
                              readings=[[w['anchor'], w['at'], w['value']] for w in row['witnesses']]))
    return found


def edge_and_decoy(held_seed):
    """What can be seen of an extra token: how many tokens of an episode are in no other one,
    whether one of them is there twice, and whether each is among the numbers asked about."""
    words = set(tokens.values())

    def look(stories):
        seen = Counter()
        for s in stories:
            own = [x for x in s['seq'] if x not in words]
            asked = {x for q, _ in s['obs'] for x in q}
            seen['episodes'] += 1
            seen[f'own tokens {len(own)}'] += 1
            seen['a token twice or more'] += len(set(own)) < len(own)
            seen['a token not asked about'] += any(x not in asked for x in own)
        return dict(seen)

    return dict(taught=look(make(held_seed, v.HELD)), decoy=look(make(held_seed, v.HELD, variant='decoy')),
                outer_edge=look(v.outer_edge(held_seed, v.HELD)))


if __name__ == '__main__':
    report = []
    for k in range(v.SETS):
        work = v.WORK / f'rest{k}'
        work.mkdir()
        shutil.copyfile(v.LIB, work / 'library')
        out = {}
        for key in ('words', 'math'):
            teach, review, held_seed = (v.FIRST_SEED[key] + 3 * k + j for j in range(3))
            math = key == 'math'
            model = v.fit(work, key, make(teach, v.TEACH, math), make(review, v.REVIEW, math))
            out[key + '_cuts'] = cuts(work, key, model, make(held_seed, v.HELD, math))
            if math:
                out['exact_splices'] = exact_splices(work, model, held_seed)
            else:
                out['second_task'] = second_task(work, k, model, teach)
                out['edge_and_decoy'] = edge_and_decoy(held_seed)
        out['ambiguous'] = ambiguous(work, k)
        report.append(out)
    (v.WORK / 'rest.json').write_text(json.dumps(report, indent=2, sort_keys=True) + '\n')
    print(json.dumps(report[0], indent=1, sort_keys=True)[:3000])
