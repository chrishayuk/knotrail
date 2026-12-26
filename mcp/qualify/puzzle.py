"""Detective puzzles from a seed, with answers worked out here."""
import json
import random
from dataclasses import dataclass

SUSPECTS = ("Ada", "Ben", "Cleo", "Dora")
MOTIVE = "motive"
WITNESSES = ("witness 1", "witness 2", "witness 3")
ALIBI = "alibi"
KINDS = (MOTIVE, *WITNESSES, ALIBI)
NEEDED = 2
YES, NO, OPEN = "yes", "no", "open"
STRANGER = "a stranger"

FACTS, MISSING, NEWS, CORRECTION, WHAT_IF, BACK = (
    "facts", "missing", "news", "correction", "what-if", "back")
STAGES = (FACTS, MISSING, NEWS, CORRECTION, WHAT_IF, BACK)

RULES = f"""Something was stolen. You decide who is accused, by these rules only.

The suspects are {", ".join(SUSPECTS)}. A suspect is accused ("yes") when all three hold:
1. The suspect has a motive.
2. At least {NEEDED} of the three witnesses saw the suspect. Witnesses can contradict each other.
3. The suspect has no alibi that stands.
Ada's alibi, if she has one, is from a stranger and always stands. Ben's would be from Ada, \
Cleo's from Ben and Dora's from Cleo. Such an alibi stands unless whoever gives it is accused \
("yes") themselves. As long as nobody has reported an alibi, there is none.
A suspect is not accused ("no") as soon as one of the three cannot hold any more, whatever is \
still unknown. Otherwise the verdict is "open": a motive or a witness statement is still \
missing. An alibi that nobody reported is never what is missing."""
VERDICTS = f"""Give the verdict on every suspect now. End with one line of JSON in this form:
{json.dumps({"answer": {name: "yes, no or open" for name in SUSPECTS}})}"""


@dataclass(frozen=True)
class Stage:
    name: str
    text: str
    answer: object
    # The same as the text, for a player that cannot read.
    changes: dict


def giver(suspect):
    at = SUSPECTS.index(suspect)
    return SUSPECTS[at - 1] if at else STRANGER


def is_seen(facts, suspect):
    """Whether enough witnesses saw a suspect. None if that is undecided."""
    said = [facts.get((suspect, witness)) for witness in WITNESSES]
    if said.count(True) >= NEEDED:
        return True
    return None if said.count(True) + said.count(None) >= NEEDED else False


def verdicts(facts):
    out = {}
    for suspect in SUSPECTS:
        is_cleared = facts.get((suspect, ALIBI)) and out.get(giver(suspect)) != YES
        parts = (facts.get((suspect, MOTIVE)), is_seen(facts, suspect), not is_cleared)
        out[suspect] = NO if False in parts else OPEN if None in parts else YES
    return out


def missing(facts, suspect):
    kinds = [] if (suspect, MOTIVE) in facts else [MOTIVE]
    if is_seen(facts, suspect) is None:
        kinds += [w for w in WITNESSES if (suspect, w) not in facts]
    return kinds


def say(fact, value):
    suspect, kind = fact
    if kind == MOTIVE:
        return f"{suspect} has {'a' if value else 'no'} motive"
    if kind == ALIBI:
        return f"{suspect} has {f'an alibi from {giver(suspect)}' if value else 'no alibi'}"
    return f"{kind} {'saw' if value else 'did not see'} {suspect}"


def bullets(facts):
    return "\n".join(f"- {say(fact, value)}." for fact, value in facts.items())


def attempt(rng):
    """One draft, or None if it asks too little."""
    all_facts = [(s, k) for s in SUSPECTS for k in KINDS]
    odds = {MOTIVE: 0.8, ALIBI: 0.6}
    first = {}
    for fact in all_facts:
        is_reported = rng.random() < (0.25 if fact[1] == ALIBI else 0.8)
        if is_reported:
            first[fact] = True if fact[1] == ALIBI else rng.random() < odds.get(fact[1], 0.65)
    absent = [fact for fact in all_facts if fact not in first]
    witness_absent = [fact for fact in absent if fact[1] != ALIBI]
    alibi_absent = [fact for fact in absent if fact[1] == ALIBI]
    if len(witness_absent) < 3 or not alibi_absent:
        return None
    opened = [s for s, v in verdicts(first).items() if v == OPEN]
    if not opened or len(set(verdicts(first).values())) < 2:
        return None
    asked = rng.choice(opened)

    arrived = rng.sample(witness_absent, 2)
    news = {fact: rng.random() < 0.7 for fact in arrived} | {rng.choice(alibi_absent): True}
    second = first | news
    wrong, retracted = rng.sample([f for f in first if f[1] != ALIBI], 2)
    third = second | {wrong: not second[wrong]}
    del third[retracted]
    supposed = {f: not third.get(f, False) for f in rng.sample(all_facts, 2)}
    fourth = third | supposed
    fifth = third | {wrong: second[wrong]}
    states = [verdicts(f) for f in (first, second, third, fourth, fifth)]
    if any(a == b for a, b in zip(states, states[1:])):
        return None

    def ask(name, text, answer, **changes):
        return Stage(name, text + "\n\n" + VERDICTS, answer, changes)

    form = json.dumps({"answer": ["motive", "witness 1"]})
    what_if = " and that ".join(say(f, v) for f, v in supposed.items())
    return [
        ask(FACTS, f"{RULES}\n\nThis is on record so far:\n{bullets(first)}", states[0],
            facts=first),
        Stage(MISSING, f"The verdict on {asked} is still open. Which facts about {asked} are "
              f"missing? List every motive or witness statement that is not on record and could "
              f"still matter. End with one line of JSON in this form:\n{form}",
              sorted(missing(first, asked)), {"suspect": asked}),
        ask(NEWS, f"News, to add to the record:\n{bullets(news)}", states[1], facts=news),
        ask(CORRECTION, f"The record has two mistakes. It is not true that {say(wrong, second[wrong])}. "
            f"The truth is that {say(wrong, third[wrong])}. And it is unknown whether "
            f"{say(retracted, True)}: what was recorded about that no longer counts.", states[2],
            wrong=(wrong, third[wrong]), retracted=retracted),
        ask(WHAT_IF, f"Only suppose, for this one question, that {what_if}. "
            f"What would the verdicts be?", states[3], facts=supposed),
        ask(BACK, f"That was only a supposition. Go back to the record as it was before it. One "
            f"thing changes in the record: the first of the two corrections was wrong after all, "
            f"so {say(wrong, second[wrong])}, as recorded at first.", states[4], wrong=(wrong, second[wrong])),
    ]


def make(seed):
    rng = random.Random(seed)
    while True:
        stages = attempt(rng)
        if stages:
            return stages


def read_answer(text):
    """The last JSON object in a reply that has an answer."""
    decoder = json.JSONDecoder()
    found = None
    at = text.find("{")
    while at >= 0:
        try:
            value, length = decoder.raw_decode(text[at:])
            if isinstance(value, dict) and "answer" in value:
                found, at = value["answer"], at + length - 1
        except ValueError:
            pass
        at = text.find("{", at + 1)
    return found


def is_right(stage, answer):
    if isinstance(stage.answer, list):
        is_list = isinstance(answer, list) and all(isinstance(a, str) for a in answer)
        return is_list and sorted({a.strip().lower() for a in answer}) == stage.answer
    if not isinstance(answer, dict):
        return False
    return {k: str(v).strip().lower() for k, v in answer.items()} == stage.answer
