# Three candidate consumers · where a binding could apply

A count on development data of 2 January 2027, made before building anything. [The program](consumers.py) fits no learner and writes no model. [All figures](results/consumers.json).

**None of the three has headroom for the binder as it stands.** In two of them its kind of rule reaches no case at all. In the third it reaches the subtraction prompts, where there is nothing to bind.

## The candidates

| Candidate | Text | Data held | Incumbent | Development data used |
|---|---|---|---|---|
| QLM arithmetic prompts | `Question: What is 579 minus 69?` | 1,000 prompts in QLM, ten groups | QLM Foundation: 0 right of 1,000 | The first 50 of each group, 500. The rest was not read |
| bAbI, tasks 1 to 3 | `Daniel journeyed to the kitchen.` … `Where is Daniel?` | 300 cases beside QLM | QLM Foundation: 0 right of 300 on its own pinned bAbI panel, which is another file | The first 50 of each task, 150. The rest was not read |
| Reasoning gym | `Tom has 58 flowers. Max gives Tom 11 flowers. How many…` | A generator with development and held-out families | The best shortcut that ignores the wording, by environment | 3,129 cases generated from the development families with a seed of this count. The held-out families were not used |

## What was counted

- **The ceiling.** The answer is a token of the text.
- **A repeated frame.** The two tokens before the answer stood earlier in the text, always followed by the same token.
- **The binder's kind of rule.** A recurring word that stands once in the case, a step of one to three tokens from it, raw or over recurring tokens. The answer is the token read, or the difference of two readings. A rule counts for a case when it is right in every other development case that has its words, and there are at least two. This is an enumeration of what such rules could reach. It is the most that a fit could find.
- **What the binder does not hold.** A sum or product of two readings. The last mention of a word that stands more than once.
- **Through the asked word.** The answer stands one to four tokens after the last mention, outside the question, of a name in the question. This is reading through one frame and answering at another. One step is chosen for all cases, on this same data.

Numerals in words are read as numbers for the count. That is supplied.

## Results

| Candidate | Cases | Answer in the text | Repeated frame: right, wrong | Binder's kind of rule: right, wrong | With sum and product | Through the asked word: right, wrong |
|---|---:|---:|---|---|---|---|
| QLM arithmetic prompts | 500 | 8 | 0, 0 | 200, 1 | 403 right, 2 split | No question apart from the statement |
| bAbI, tasks 1 to 3 | 150 | 150 | 0, 0 | 0, 0 | 0 | 41, 9, all in task 1 |
| Reasoning gym | 3,129 | 1,197 | 0, 220 | 0, 0 | 0 | 508, 2,165 |

**Split by the incumbent.**

- **Arithmetic.** The incumbent is wrong on every case, so all 200 are gains. They are the four groups of subtraction, 50 of 50 in each. Addition would take the four groups of sums as well, and the binder has not acquired it. Products and the bracketed prompts are out of reach.
- **bAbI.** The incumbent is wrong on every case and the binder's kind of rule reaches none.
- **Reasoning gym,** by environment, 400 cases each and 329 for `reuse`:

| Environment | Best shortcut right | Binder's kind of rule | Through the asked word, right at some step | At the one best step: right, wrong |
|---|---:|---:|---:|---|
| `binding` | 400 | 0 | 400 | 268, 132 |
| `add_subtract` | 400 | 0 | 130 | 89, 311 |
| `transfer` | 400 | 0 | 6 | 3, 271 |
| `distractors` | 400 | 0 | 61 | 38, 362 |
| `replacement` | 400 | 0 | 100 | 67, 333 |
| `multiply_divide` | 100 | 0 | 47 | 31, 210 |
| `multi_step` | 110 | 0 | 16 | 10, 345 |
| `reuse` | 50 | 0 | 2 | 2, 201 |

## What this says of each

- **QLM arithmetic prompts: headroom, and no binding.** Each group is one fixed construction with two numbers. A rule on `minus` reads both and the acquired subtraction does the rest. There is no frame to tell apart and nothing a guard or a label would add. QLM's zero is a matter of its vocabulary, as its own notes say. A gain here would show a calculator.
- **bAbI: no headroom for this binder.** The names and the six places stand in many cases, so nothing is a value in the binder's sense, and the asked name stands several times, where the binder wants its anchor once. Reading the place after the last mention of the asked name gets 41 of 50 in task 1 and is wrong on 9. Tasks 2 and 3 ask about a thing that somebody carries, which needs two facts.
- **Reasoning gym: no headroom for this binder.** Its rules reach none of 3,129 cases. The number wanted stands beside the asked name, and the binder has no anchor that comes from the question. Where reading beside the asked name would be enough, in `binding`, a shortcut is already right on all 400. In five environments of eight a shortcut is right on every case. The three where the shortcuts fail need multiplication, several steps or one amount given through another.

## What the three have in common

**The binder answers a fixed question about a statement. These consumers ask a question that names what to read.** In its own task the query is compared with a value that a fixed word pointed at. Here the word to start from is in the question, and it often stands more than once. Two things are missing for all three, and both are changes to the learner, not to a guard:

- an anchor taken from the question;
- the last mention of a word that stands several times.

With both, bAbI task 1 and the gym's `binding` come into reach, and in the gym the incumbent is already perfect there.

## Limits of the count

- Development halves and development families only. Nothing here is a result on a consumer.
- One step for all cases is a crude reader. A step for each construction would do better in `binding`, and would be a taught rule.
- The gym's incumbent is the best of its shortcuts on these same cases, by environment. No answer case by case was available, so the split is by environment.
- The bAbI file held here is not the one QLM pins, so QLM's zero is quoted from its own panel.
- Three candidates from what is held. Records with one fixed layout and many values, such as logs or forms, were not among the data held with an incumbent.
