"""The taught episodes. One episode states one transfer: giver A hands object C to recipient B."""
import itertools
import random

# The four taught constructions. A, B and C stand for the giver, the recipient and the object.
CONSTRUCTIONS = ['A gave B the C', 'B received the C from A',
                 'the C was given to B by A', 'A handed the C over to B']
# Words that may be put in before any token of an episode.
PADDING = ['really', 'quietly', 'just', 'yesterday']
# Every taught word has one fixed number, the same in all episodes.
TOKENS = {'gave': 231, 'received': 495, 'from': 473, 'was': 341, 'given': 480, 'to': 456, 'by': 440, 'handed': 318, 'over': 435, 'the': 439, 'really': 305, 'quietly': 433, 'just': 117, 'yesterday': 293}
# An episode's own numbers are the hundred from its id times this.
VALUE_RANGE = 100
# Up to this many padding words go before a token.
MOST_PADDING = 3
ROLES = 'ABC'


def make(seed, n):
    """n episodes of each construction. Each has an id, the sequence, the observations, the
    number f of its construction and, for whoever scores, the values of the three roles."""
    out = []
    for f, pattern in enumerate(CONSTRUCTIONS):
        for i in range(n):
            uid = seed * 1000 + f * 100 + i
            r = random.Random(uid)
            # Five numbers of this episode alone: the three roles and two bystanders.
            a, b, c, d, h = r.sample(range(uid * VALUE_RANGE, uid * VALUE_RANGE + VALUE_RANGE), 5)
            values = dict(A=a, B=b, C=c)
            seq = []
            for word in pattern.split():
                if i:  # The first episode of a construction has no padding.
                    seq.extend(TOKENS[r.choice(PADDING)] for _ in range(r.randrange(MOST_PADDING + 1)))
                seq.append(values[word] if word in values else TOKENS[word])
            universe = [a, b, c, d, h]
            r.shuffle(universe)
            obs = [[[p, q], answer(p, q, a, b, c)] for p, q in itertools.product(universe, repeat=2)]
            out.append(dict(id=uid, seq=seq, obs=obs, f=f, values=values, bystanders=[d, h]))
    return out


def answer(p, q, giver, recipient, thing):
    """What happened to p's holding of q: +1 if p received it, -1 if p gave it away, else 0."""
    return int(q == thing) * (int(p == recipient) - int(p == giver))
