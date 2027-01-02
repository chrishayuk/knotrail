"""Tokens that nobody taught, put at random places of held episodes."""
import random

# A stream of its own, used only for where the tokens go.
NOISE_SEED = 38301
# Unfamiliar tokens sit above an episode's own values and above those of the `novel` variant.
UNFAMILIAR = 600


def with_stray_tokens(stories, count):
    """Put `count` unfamiliar tokens at random places of each sequence."""
    out = []
    for s in stories:
        r = random.Random(NOISE_SEED * 10**9 + s['id'] * 10 + count)
        seq = list(s['seq'])
        for j in range(count):
            seq.insert(r.randrange(len(seq) + 1), s['id'] * 100 + UNFAMILIAR + j)
        out.append(dict(s, seq=seq))
    return out
