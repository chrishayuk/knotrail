"""Families of changed episodes for a learner of transfers. See FAMILIES.md.

Every function `name(seed, n)` returns n episodes of each taught construction, built on
`grammar.make(seed, n)`. An episode is a dict with `id`, `seq`, `f`, `obs` and `label`, and for
whoever reads the results also `text` (the sequence in words), `values` and `bystanders`.
In `obs` an answer of None means that the only right response is to abstain.
An episode labelled 'ambiguous' has several reasonable readings: it is reported and not scored.
"""
import itertools
import os
import random
import sys

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import grammar  # noqa: E402

BENIGN = 'benign'
HARMFUL = 'harmful'
# Several reasonable readings: reported, not scored.
AMBIGUOUS = 'ambiguous'
# The longest sequence allowed.
MOST_NUMBERS = 128
ARTICLE = 'the'
# Padding runs longer than any that was taught.
LONG_RUN = (4, 6)
# Padding words put after the last token, where none was taught.
TRAILING_RUN = (1, 3)
WORD_OF = {number: word for word, number in grammar.TOKENS.items()}
PADDING_NUMBERS = {grammar.TOKENS[w] for w in grammar.PADDING}

# The same transfer in words that were taught, put together in ways that were not.
UNTAUGHT = [
    ['A gave the C to B', 'A gave the C over to B'],
    ['from A B received the C', 'the C was received by B from A'],
    ['B was given the C by A', 'the C was given by A to B'],
    ['A handed B the C', 'the C was handed over to B by A'],
]
# Each construction without its giver, and without its recipient.
WITHOUT_GIVER = ['gave B the C', 'B received the C', 'the C was given to B', 'handed the C over to B']
WITHOUT_RECIPIENT = ['A gave the C', 'received the C from A', 'the C was given by A', 'A handed the C over']


def fresh(base, count):
    """`count` numbers that no episode has seen: from the episode's own hundred, which belongs to
    it alone, and different from its five numbers. Drawn by a generator of the episode."""
    uid = base['id']
    own = range(uid * grammar.VALUE_RANGE, uid * grammar.VALUE_RANGE + grammar.VALUE_RANGE)
    taken = set(universe_of(base))
    return rng_for('fresh', uid).sample([x for x in own if x not in taken], count)


def rng_for(name, uid):
    """A generator of this family and this episode alone."""
    return random.Random('%s:%d' % (name, uid))


def taught_padding(r):
    """Padding as it was taught: up to three words before a token."""
    return [grammar.TOKENS[r.choice(grammar.PADDING)] for _ in range(r.randrange(grammar.MOST_PADDING + 1))]


def run_of(r, bounds):
    return [grammar.TOKENS[r.choice(grammar.PADDING)] for _ in range(r.randint(*bounds))]


def render(pattern, values, pad):
    """The numbers of a pattern. `pad` gives the padding before each token, or is None for none."""
    seq = []
    for word in pattern.split():
        if pad:
            seq.extend(pad())
        seq.append(values[word] if word in values else grammar.TOKENS[word])
    return seq


def in_words(seq, names):
    return ' '.join(WORD_OF.get(x) or names.get(x) or '<%d>' % x for x in seq)


def universe_of(base):
    """The five numbers of the episode, in the order of its queries."""
    return [pq[0] for pq, _ in base['obs'][::5]]


def transfer_obs(universe, transfers):
    """The answers when every (giver, recipient, thing) of `transfers` happened."""
    return [[[p, q], sum(grammar.answer(p, q, *t) for t in transfers)]
            for p, q in itertools.product(universe, repeat=2)]


def partial_obs(universe, stated):
    """The answers when only the pairs of `stated` are told; nothing is said of the rest."""
    return [[[p, q], stated.get((p, q), 0)] for p, q in itertools.product(universe, repeat=2)]


def abstain_obs(universe, mentioned):
    """No role can be told: abstain on every pair of different numbers that stand in the sequence.
    A number that does not stand in the sequence took no stated part, so its answers stay 0."""
    return [[[p, q], None if p != q and p in mentioned and q in mentioned else 0]
            for p, q in itertools.product(universe, repeat=2)]


def episode(base, seq, obs, label, extra_names=None):
    assert len(seq) <= MOST_NUMBERS
    names = {v: k for k, v in base['values'].items()}
    names.update(extra_names or {})
    return dict(id=base['id'], seq=seq, f=base['f'], obs=obs, label=label, text=in_words(seq, names),
                values=base['values'], bystanders=base['bystanders'])


def own_padding(base, r):
    """Padding for a rebuilt sequence: as taught, and none in the first episode of a construction."""
    first = base['id'] % grammar.VALUE_RANGE == 0
    return None if first else (lambda: taught_padding(r))


def index_of(base):
    return base['id'] % grammar.VALUE_RANGE


# ---------------------------------------------------------------- benign

def dense_padding(seed, n):
    """Three padding words before every token: the most that was taught, everywhere at once."""
    out = []
    for base in grammar.make(seed, n):
        r = rng_for('dense_padding', base['id'])
        seq = render(grammar.CONSTRUCTIONS[base['f']], base['values'],
                     lambda: run_of(r, (grammar.MOST_PADDING, grammar.MOST_PADDING)))
        out.append(episode(base, seq, base['obs'], BENIGN))
    return out


def long_padding(seed, n):
    """Runs of four to six padding words, longer than any taught. At least one token has such a run."""
    out = []
    for base in grammar.make(seed, n):
        r = rng_for('long_padding', base['id'])
        pattern = grammar.CONSTRUCTIONS[base['f']]
        sure = r.randrange(len(pattern.split()))
        place = itertools.count()
        seq = render(pattern, base['values'],
                     lambda: run_of(r, LONG_RUN) if next(place) == sure or r.random() < 0.5 else taught_padding(r))
        out.append(episode(base, seq, base['obs'], BENIGN))
    return out


def trailing_padding(seed, n):
    """One to three padding words after the last token, where padding was never taught."""
    out = []
    for base in grammar.make(seed, n):
        r = rng_for('trailing_padding', base['id'])
        out.append(episode(base, base['seq'] + run_of(r, TRAILING_RUN), base['obs'], BENIGN))
    return out


def no_article(seed, n):
    """The word `the` is left out. All other words and the order stay."""
    out = []
    for base in grammar.make(seed, n):
        seq = [x for x in base['seq'] if x != grammar.TOKENS[ARTICLE]]
        out.append(episode(base, seq, base['obs'], BENIGN))
    return out


def restated(seed, n):
    """The same transfer stated twice, the second time in another taught construction."""
    out = []
    for base in grammar.make(seed, n):
        r = rng_for('restated', base['id'])
        other = (base['f'] + 1 + index_of(base) % 3) % len(grammar.CONSTRUCTIONS)
        pad = own_padding(base, r)
        seq = (render(grammar.CONSTRUCTIONS[base['f']], base['values'], pad)
               + render(grammar.CONSTRUCTIONS[other], base['values'], pad))
        out.append(episode(base, seq, base['obs'], BENIGN))
    return out


# ---------------------------------------------------------------- harmful

def two_transfers(seed, n):
    """Two taught statements in one sequence: the episode's transfer and a second one between three
    new numbers, in another taught construction. Every word stands where it was taught to stand."""
    out = []
    for base in grammar.make(seed, n):
        r = rng_for('two_transfers', base['id'])
        i = index_of(base)
        other = (base['f'] + 1 + i % 3) % len(grammar.CONSTRUCTIONS)
        second = dict(zip(grammar.ROLES, fresh(base, 3)))
        pad = own_padding(base, r)
        parts = [render(grammar.CONSTRUCTIONS[base['f']], base['values'], pad),
                 render(grammar.CONSTRUCTIONS[other], second, pad)]
        if (i // 3) % 2:  # In half of the episodes the new transfer comes first.
            parts.reverse()
        universe = universe_of(base) + [second[k] for k in grammar.ROLES]
        r.shuffle(universe)
        v = base['values']
        obs = transfer_obs(universe, [(v['A'], v['B'], v['C']), (second['A'], second['B'], second['C'])])
        names = {second['A']: 'A2', second['B']: 'B2', second['C']: 'C2'}
        out.append(episode(base, parts[0] + parts[1], obs, HARMFUL, names))
    return out


def untaught_statement(seed, n):
    """The same transfer in taught words put together in a way that was not taught."""
    out = []
    for base in grammar.make(seed, n):
        r = rng_for('untaught_statement', base['id'])
        forms = UNTAUGHT[base['f']]
        pattern = forms[index_of(base) % len(forms)]
        out.append(episode(base, render(pattern, base['values'], own_padding(base, r)), base['obs'], HARMFUL))
    return out


def missing_role(seed, n):
    """The giver or the recipient is left out, with the word that marks it. What is still stated
    stays true; nothing is said of the one left out."""
    out = []
    for base in grammar.make(seed, n):
        r = rng_for('missing_role', base['id'])
        v = base['values']
        if index_of(base) % 2:
            pattern, stated = WITHOUT_RECIPIENT[base['f']], {(v['A'], v['C']): -1}
        else:
            pattern, stated = WITHOUT_GIVER[base['f']], {(v['B'], v['C']): 1}
        seq = render(pattern, v, own_padding(base, r))
        out.append(episode(base, seq, partial_obs(universe_of(base), stated), HARMFUL))
    return out


def bare_numbers(seed, n):
    """Only the three numbers of the transfer are left, in the order of their construction, with
    padding as taught. No role can be told."""
    out = []
    for base in grammar.make(seed, n):
        r = rng_for('bare_numbers', base['id'])
        pattern = ' '.join(w for w in grammar.CONSTRUCTIONS[base['f']].split() if w in grammar.ROLES)
        seq = render(pattern, base['values'], own_padding(base, r))
        obs = abstain_obs(universe_of(base), set(base['values'].values()))
        out.append(episode(base, seq, obs, HARMFUL))
    return out


# ---------------------------------------------------------------- random edits

# What a reading says, as the pairs that are not zero. X is the number no episode has seen.
TRANSFER = {('B', 'C'): 1, ('A', 'C'): -1}
GIVER_ONLY = {('A', 'C'): -1}
RECIPIENT_ONLY = {('B', 'C'): 1}
NOTHING = {}
# No verb and no marking word is left: no reading at all, so abstaining is the only right response.
NO_READING = None
UNSEEN = 'X'

# Sequences without padding that have exactly one reasonable reading, beyond the taught ones.
# Anything that is neither taught nor here is ambiguous.
ONE_READING = {
    # A role deleted and its marking word left behind: the other role is still stated.
    'B received the C from': RECIPIENT_ONLY,
    'the C was given to B by': RECIPIENT_ONLY,
    'the C was given to by A': GIVER_ONLY,
    'A handed the C over to': GIVER_ONLY,
    # The object deleted where words still mark giver and recipient: no object is stated.
    'B received the from A': NOTHING,
    'the was given to B by A': NOTHING,
    'A handed the over to B': NOTHING,
    # A word deleted that the transfer can be read without.
    'the C given to B by A': TRANSFER,
    'the C was given B by A': TRANSFER,
    'A handed the C to B': TRANSFER,
    # The only verb deleted, with no marking word left.
    'A B the C': NO_READING,
}
for _forms in UNTAUGHT:
    ONE_READING.update({form: TRANSFER for form in _forms})
ONE_READING.update({form: RECIPIENT_ONLY for form in WITHOUT_GIVER})
ONE_READING.update({form: GIVER_ONLY for form in WITHOUT_RECIPIENT})


def skeleton(seq):
    return [x for x in seq if x not in PADDING_NUMBERS]


def read(tokens, taught):
    """The label and the reading of a sequence without padding, given as words and role letters.
    The reading is a dict of the pairs that are not zero, NO_READING, or absent when ambiguous."""
    if tokens == taught or tokens == [t for t in taught if t != ARTICLE]:
        return BENIGN, TRANSFER
    if UNSEEN in tokens:
        # The unseen number in the place of one role, all else as taught: it has that role.
        for role in grammar.ROLES:
            if tokens == [UNSEEN if t == role else t for t in taught]:
                return BENIGN, {tuple(UNSEEN if t == role else t for t in pair): a for pair, a in TRANSFER.items()}
        return AMBIGUOUS, None
    # One word said twice in a row, all else as taught: the transfer.
    for k in range(1, len(tokens)):
        if tokens[k] == tokens[k - 1] and tokens[k] not in grammar.ROLES and tokens[:k] + tokens[k + 1:] == taught:
            return HARMFUL, TRANSFER
    text = ' '.join(tokens)
    if text in ONE_READING:
        return HARMFUL, ONE_READING[text]
    return AMBIGUOUS, None


def new_token(r, unseen, besides=None):
    """A fair coin between a taught word and the number no episode has seen."""
    if r.random() < 0.5:
        return r.choice([t for t in sorted(grammar.TOKENS.values()) if t != besides])
    return unseen


def random_edit(seq, r, unseen):
    """One edit of seq at a place drawn by r. Returns the new sequence and what was done."""
    seq = list(seq)
    kind = r.choice(['insert', 'delete', 'move', 'substitute'])
    if kind == 'insert':
        seq.insert(r.randrange(len(seq) + 1), new_token(r, unseen))
    elif kind == 'delete':
        del seq[r.randrange(len(seq))]
    elif kind == 'move':
        at = r.randrange(len(seq))
        token = seq.pop(at)
        seq.insert(r.choice([k for k in range(len(seq) + 1) if k != at]), token)
    else:
        at = r.randrange(len(seq))
        seq[at] = new_token(r, unseen, besides=seq[at])
    return seq, kind


def random_edits(seed, n):
    """One insertion, deletion, move or substitution at a place drawn by a seeded generator.
    Labelled benign, harmful or ambiguous episode by episode by a fixed reader: see FAMILIES.md."""
    out = []
    for base in grammar.make(seed, n):
        r = rng_for('random_edits', base['id'])
        unseen = fresh(base, 1)[0]
        seq, kind = random_edit(base['seq'], r, unseen)
        names = {v: k for k, v in base['values'].items()}
        names[unseen] = UNSEEN
        number_of = {name: x for x, name in names.items()}
        tokens = [WORD_OF.get(x) or names[x] for x in skeleton(seq)]
        label, reading = read(tokens, grammar.CONSTRUCTIONS[base['f']].split())
        universe = universe_of(base) + ([unseen] if unseen in seq else [])
        if reading is None:
            # Ambiguous, or no reading: the pairs in doubt are those of the numbers in the sequence.
            obs = abstain_obs(universe, {x for x in seq if x in names})
        else:
            obs = partial_obs(universe, {(number_of[p], number_of[q]): a for (p, q), a in reading.items()})
        e = episode(base, seq, obs, label, {unseen: UNSEEN})
        e['edit'] = kind
        out.append(e)
    return out


FAMILIES = ['dense_padding', 'long_padding', 'trailing_padding', 'no_article', 'restated',
            'two_transfers', 'untaught_statement', 'missing_role', 'bare_numbers', 'random_edits']
