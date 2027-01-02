"""The forms of `untaught_statement` one by one. Two of them are word orders of the first run,
which the guard was built against, and are reported apart from the six others.

This fits the models of each seed set again, from the same seeds and with the same binaries,
because the verdict run kept totals for each family and not for each form.
"""
import json
import shutil

import verdict as v

# The arrangements that are development conditions.
DEVELOPMENT = ('A gave the C to B', 'from A B received the C')
COUNTS = ('episodes', 'answers', 'right', 'wrong', 'abstained', 'nonzero', 'nonzero_right',
          'nonzero_wrong')


def form_of(story):
    return ' '.join(w for w in story['text'].split() if w not in v.grammar.PADDING)


totals = {}
for k in range(v.SETS):
    work = v.WORK / f'forms{k}'
    work.mkdir()
    shutil.copyfile(v.LIB, work / 'library')
    teach, review, held_seed = (v.FIRST_SEED['words'] + 3 * k + j for j in range(3))
    model = v.fit(work, 'words', v.make(teach, v.TEACH), v.make(review, v.REVIEW))
    fork, pin = v.framed(work, 'words', model)
    groups = {}
    for s in v.families.untaught_statement(held_seed, v.HELD):
        groups.setdefault(form_of(s), []).append(s)
    for form, stories in groups.items():
        scored = v.score(stories, v.audit(work, fork, pin, stories))
        for arm in v.ARMS:
            t = totals.setdefault(form, {}).setdefault(arm, dict.fromkeys(COUNTS, 0))
            for c in COUNTS:
                t[c] += scored[arm][c]
    shutil.rmtree(work)
report = dict(development=list(DEVELOPMENT), forms=totals)
(v.WORK / 'untaught_forms.json').write_text(json.dumps(report, indent=2, sort_keys=True) + '\n')
for form, t in totals.items():
    mark = 'development' if form in DEVELOPMENT else ''
    print(f"{form:34} plain right {t['plain']['right']:5} wrong {t['plain']['wrong']:4} "
          f"abstained {t['plain']['abstained']:5} | guarded right {t['guarded']['right']} "
          f"wrong {t['guarded']['wrong']}  {mark}")
