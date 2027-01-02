"""How often could a binding apply in three candidate consumers? A count on development data,
with no learner: nothing is fitted and stored, and no model is written.

For each case it counts, in order of strictness:

- the ceiling: the answer is a token of the text;
- a repeated frame: the two tokens before the answer stood earlier in the text, always followed
  by the same token;
- the binder's kind of rule, by enumeration: one recurring word that stands once in the case,
  a step of one to three tokens from it, raw or over recurring tokens, and the answer is the
  token read or the difference of two such readings. A rule counts for a case if it is right in
  every other development case that has its words, and there are at least two of those;
- the same with what the binder does not hold: a sum or a product of two readings, and the last
  occurrence of a word that stands more than once;
- through the asked word: the answer stands one to four tokens after the last mention, outside
  the question, of a word of the question. This is reading through one frame and answering at
  another.
"""
from collections import Counter, defaultdict
import json
import re
import sys

ARITHMETIC, BABI, GYM, OUT = sys.argv[1:5]
# Development halves: the first of each group, in file order. The rest is not read.
ARITHMETIC_EACH, BABI_EACH = 50, 50
STEPS = (1, 2, 3)
ASKED_STEPS = (1, 2, 3, 4)
FRAME = 2
# A rule needs this many other cases with its words, as a fit needs more than one episode.
SUPPORT = 2
ENVIRONMENTS = ('binding', 'add_subtract', 'transfer', 'multiply_divide', 'distractors',
                'replacement', 'reuse', 'multi_step')
UNITS = ('zero one two three four five six seven eight nine ten eleven twelve thirteen fourteen '
         'fifteen sixteen seventeen eighteen nineteen').split()
TENS = 'twenty thirty forty fifty sixty seventy eighty ninety'.split()
NUMBER = {w: i for i, w in enumerate(UNITS)}
NUMBER.update({t: 10 * (i + 2) for i, t in enumerate(TENS)})
NUMBER.update({f'{t}-{u}': 10 * (i + 2) + j for i, t in enumerate(TENS)
               for j, u in enumerate(UNITS[1:10], 1)})
TOKEN = re.compile(r'[A-Za-z]+(?:-[A-Za-z]+)*|\d+|[^\sA-Za-z\d]')


def split(text):
    """Tokens. A numeral in words is read as its number, which is supplied to the count."""
    return [str(NUMBER[t.lower()]) if t.lower() in NUMBER else t for t in TOKEN.findall(text)]


def number(token):
    return int(token) if token.lstrip('-').isdigit() else None


def load():
    """Each candidate's development cases: a group, the tokens, the asked part and the answer."""
    sets = {}
    seen, cases = Counter(), []
    for c in json.load(open(ARITHMETIC))['cases']:
        seen[c['group']] += 1
        if seen[c['group']] <= ARITHMETIC_EACH:
            cases.append(dict(group=c['group'], text=split(c['prompt']), asked=[], answer=c['expected']))
    sets['QLM arithmetic prompts'] = cases
    seen, cases = Counter(), []
    for line in open(BABI):
        c = json.loads(line)
        seen[c['task']] += 1
        if seen[c['task']] <= BABI_EACH:
            asked = split(c['question'])
            cases.append(dict(group=f"task {c['task']}", text=split(c['passage']) + asked, asked=asked,
                              answer=c['answer']))
    sets['bAbI, tasks 1 to 3'] = cases
    cases = []
    for e in ENVIRONMENTS:
        answers = {}
        for line in open(f'{GYM}/env-{e}/private/items.jsonl'):
            key = json.loads(line)['key']
            answers[key['id']] = key['answer']
        for line in open(f'{GYM}/env-{e}/public/observations.jsonl'):
            c = json.loads(line)
            if not isinstance(answers[c['id']], int):
                continue
            sentences = re.split(r'(?<=[.?])\s+', c['text'])
            asked = split(next(s for s in sentences if s.endswith('?')))
            cases.append(dict(group=e, text=split(c['text']), asked=asked, answer=str(answers[c['id']])))
    sets['Reasoning gym, development families'] = cases
    return sets


def readings(text, recurring, last):
    """What each (word, step, way) reads in one case."""
    out = {}
    where = defaultdict(list)
    for i, t in enumerate(text):
        where[t].append(i)
    for word, at in where.items():
        if word not in recurring or (len(at) > 1) != last:
            continue
        for direction in (1, -1):
            raw = [text[j] for j in range(at[-1] + direction, (len(text) if direction > 0 else -1), direction)]
            values = [t for t in raw if t not in recurring]
            for step in STEPS:
                for way, row in (('raw', raw), ('skip', values)):
                    if step <= len(row):
                        out[(word, direction * step, way)] = row[step - 1]
    return out


COMBINE = dict(copy=None, difference=lambda a, b: a - b, sum=lambda a, b: a + b, product=lambda a, b: a * b)


def rules_of(read, answer, kinds):
    """The rules that give this answer in this case."""
    found = []
    by_value = defaultdict(list)
    for key, value in read.items():
        by_value[value].append(key)
    if 'copy' in kinds:
        found += [('copy', key) for key in by_value.get(answer, [])]
    target = number(answer)
    if target is None:
        return found
    numbers = {key: number(value) for key, value in read.items() if number(value) is not None}
    by_number = defaultdict(list)
    for key, value in numbers.items():
        by_number[value].append(key)
    for key, a in numbers.items():
        if 'difference' in kinds:
            found += [('difference', key, other) for other in by_number.get(a - target, []) if other != key]
        if 'sum' in kinds:
            found += [('sum', key, other) for other in by_number.get(target - a, []) if key < other]
        if 'product' in kinds and a and target % a == 0:
            found += [('product', key, other) for other in by_number.get(target // a, []) if key < other]
    return found


def apply(rule, read):
    values = [read.get(key) for key in rule[1:]]
    if None in values:
        return None
    if rule[0] == 'copy':
        return values[0]
    numbers = [number(v) for v in values]
    return None if None in numbers else str(COMBINE[rule[0]](*numbers))


def enumerate_rules(cases, kinds, last):
    """For each case: right, wrong, split or uncovered, by the rules that hold in every other
    case with their words."""
    count = Counter(t for c in cases for t in set(c['text']))
    recurring = {t for t, n in count.items() if n >= 2}
    reads = [readings(c['text'], recurring, last) for c in cases]
    holders = defaultdict(set)
    for i, c in enumerate(cases):
        for t in set(c['text']):
            holders[t].add(i)
    right = defaultdict(set)
    for i, (c, read) in enumerate(zip(cases, reads)):
        for rule in rules_of(read, c['answer'], kinds):
            right[rule].add(i)
    votes = defaultdict(set)
    for rule, ok in right.items():
        have = set.intersection(*(holders[key[0]] for key in rule[1:]))
        missed = have - ok
        if len(ok) > SUPPORT and not missed:
            for i in ok:
                votes[i].add(cases[i]['answer'])
        elif len(ok) >= SUPPORT and len(missed) == 1:
            i = next(iter(missed))
            got = apply(rule, reads[i])
            if got is not None:
                votes[i].add(got)
    tally = Counter()
    for i, c in enumerate(cases):
        v = votes.get(i)
        tally['uncovered' if not v else 'split' if len(v) > 1 else 'right' if v == {c['answer']} else 'wrong'] += 1
    return dict(tally)


def repeated_frame(case):
    text = case['text']
    frame, after = text[-FRAME:], set()
    for i in range(len(text) - FRAME):
        if text[i:i + FRAME] == frame:
            after.add(text[i + FRAME])
    return None if len(after) != 1 else after == {case['answer']}


def through_asked(cases):
    """The best single step after the last mention of an asked word, and the ceiling over steps."""
    per_step, ceiling, have = Counter(), 0, 0
    wrong = Counter()
    for c in cases:
        body = c['text'][:len(c['text']) - len(c['asked'])] if c['text'][-len(c['asked']):] == c['asked'] \
            else c['text'][len(c['asked']):]
        count = Counter(c['asked'])
        shared = [t for t in dict.fromkeys(c['asked']) if t in body and t[0].isupper()]
        if not c['asked'] or not shared:
            continue
        have += 1
        hit = False
        for step in ASKED_STEPS:
            got = set()
            for t in shared:
                at = len(body) - 1 - body[::-1].index(t)
                if at + step < len(body):
                    got.add(body[at + step])
            if got == {c['answer']}:
                per_step[step] += 1
                hit = True
            elif got:
                wrong[step] += 1
        ceiling += hit
    best = max(ASKED_STEPS, key=lambda s: per_step[s]) if per_step else None
    return dict(cases_with_an_asked_name=have, right_at_some_step=ceiling, best_step=best,
                right_at_best_step=per_step[best] if best else 0, wrong_at_best_step=wrong[best] if best else 0)


def count(cases):
    frames = [repeated_frame(c) for c in cases]
    return dict(
        cases=len(cases),
        answer_in_text=sum(c['answer'] in c['text'] for c in cases),
        repeated_frame=dict(right=frames.count(True), wrong=frames.count(False)),
        binder=enumerate_rules(cases, ('copy', 'difference'), False),
        binder_copy_only=enumerate_rules(cases, ('copy',), False),
        with_sum_and_product=enumerate_rules(cases, ('copy', 'difference', 'sum', 'product'), False),
        with_last_occurrence=enumerate_rules(cases, ('copy', 'difference'), True),
        through_asked_word=through_asked(cases))


if __name__ == '__main__':
    report = {}
    for name, cases in load().items():
        groups = defaultdict(list)
        for c in cases:
            groups[c['group']].append(c)
        report[name] = dict(all=count(cases), groups={g: count(rows) for g, rows in groups.items()})
        print(name, json.dumps(report[name]['all']))
        for g, r in report[name]['groups'].items():
            print('   ', g, r['cases'], 'in text', r['answer_in_text'], 'binder', r['binder'], 'sum/product',
                  r['with_sum_and_product'], 'last', r['with_last_occurrence'], 'asked', r['through_asked_word'])
    json.dump(report, open(OUT, 'w'), indent=2, sort_keys=True)
