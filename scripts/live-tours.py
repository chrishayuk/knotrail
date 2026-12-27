"""Record the CLI's live demos, one process per step. Pass --write to update."""
from pathlib import Path
import json, os, shutil, subprocess, sys, tempfile

root = Path(__file__).resolve().parents[1]
os.chdir(root)
subprocess.run(['cargo', 'build', '--locked', '-p', 'knotrail-cli'], check=True)
cli = root / os.getenv('CARGO_TARGET_DIR', 'target') / 'debug' / 'knotrail'
TELLS = ['id', 'name', 'reads', 'value', 'waits_for']
WAITING = None
KEPT = 'kept_with_new_provenance'
plans = root / 'cli/plans'
# label, command, what to notice, the operations it decides
shop = [
    ('Ada approves', 'observe shop ada=1 delivery=10 backup=4',
     'Payment needs the order total and two of three approvals. It waits and names what is missing.',
     dict(payment=WAITING, stock=10)),
    ('The price arrives', 'observe shop price=2.5',
     'Total was waiting for the price and completes. Payment still waits for one more approval.',
     dict(total=30, payment=WAITING)),
    ('Grace approves', 'observe shop grace=1',
     'One arrival completes the approval and then the payment. Nobody has to ask again.',
     dict(approval=1, payment=30)),
    ('Grace withdraws', 'withdraw shop 2 grace',
     'The approval no longer counts, so payment waits again. The record of it stays.',
     dict(approval=WAITING, payment=WAITING)),
    ('Edsger approves', 'observe shop edsger=1',
     'A different second approval arrives. Payment completes for the same amount, for another reason.',
     dict(approval=1, payment=30)),
    ('A delivery falls short', 'observe shop delivery=3',
     'Buyer sees less than 10 and decides to connect the backup. Edits apply from the next tick, so stock is still 3.',
     dict(stock=3, buyer=1)),
    ('The graph has changed', 'observe shop',
     'Stock now reads the backup too. Buyer added that connection. Nobody edited the graph by hand.',
     dict(stock=7, buyer=2)),
    ('Correct the past', 'correct shop 4 delivery 12',
     'The report was wrong and 12 arrived. Buyer never had a reason to act, so the later graph has no backup connection.',
     dict(stock=12, buyer=0)),
]
audit = [
    ('Add 3 and 4', 'observe sales left=3 right=4',
     'Bill needs the total. Audit reads the same total and records how it came about.',
     dict(total=7, bill=70)),
    ('Swap the operands', 'revise sales audit-swapped.json',
     'The total is worked out again and is still 7. Bill is kept. Only audit runs, because the way to 7 has changed.',
     dict(total=7, bill=70)),
    ('Swap them back', 'revise sales audit.json',
     'Every result was seen before, so nothing runs. The graph and the audit are exactly what they were.',
     dict(total=7, bill=70)),
    ('Change a number', 'observe sales left=5',
     'Now the total itself is different, so bill runs as well.',
     dict(total=9, bill=90)),
]


def record(start, steps):
    frames = []
    with tempfile.TemporaryDirectory() as tmp:
        for plan in plans.glob('*.json'):
            shutil.copy(plan, tmp)

        def run(command):
            out = subprocess.run([cli, 'live', *command.split()], cwd=tmp, capture_output=True, text=True, check=True)
            return json.loads(out.stdout)
        run(start)
        for label, command, reason, expected in steps:
            status = run(command)
            operations = {o['name']: o for o in status['operations']}
            for name, value in expected.items():
                assert operations[name].get('value') == value, (label, name, operations[name])
                assert (value is WAITING) == ('waits_for' in operations[name]), (label, name)
            told = [{k: o[k] for k in TELLS if k in o} for o in status['operations']]
            for o in told:
                if 'waits_for' in o:
                    o['waits_for'] = [w['name'] for w in o['waits_for']]
            places = lambda field: [[r['tick'], r['id']] for r in status[field]]
            frames.append(dict(label=label, command='knotrail live ' + command, reason=reason, tick=status['tick'],
                               commit=status['commit'], ran=places('ran'), kept=places(KEPT), operations=told))
    return frames


recordings = dict(shop=record('demo shop', shop), audit=record('start sales audit.json', audit))

frames = recordings['shop']
reads = lambda frame: next(o['reads'] for o in frame['operations'] if o['name'] == 'stock')
assert [reads(f) for f in frames[-3:]] == [['8'], ['9', '8'], ['8']]
assert frames[-1]['commit'] == frames[0]['commit'] != frames[-2]['commit']

first, swapped, back, changed = recordings['audit']
TOTAL, BILL, AUDIT = '3', '4', '5'
ids = lambda pairs: [id for _, id in pairs]
fingerprint = lambda frame: next(o['value'] for o in frame['operations'] if o['id'] == AUDIT)
assert (ids(swapped['ran']), ids(swapped['kept'])) == ([TOTAL, AUDIT], [BILL])
assert back['ran'] == [] and back['operations'] == first['operations'] and back['commit'] == first['commit']
assert fingerprint(swapped) != fingerprint(first) and BILL in ids(changed['ran'])

files = []
swift = '// Generated by scripts/live-tours.py from cli/plans\n'
for name, frames in recordings.items():
    data = json.dumps(dict(frames=frames), ensure_ascii=False, separators=(',', ':'))
    files.append((f'docs/operations/{name}.json', data + '\n'))
    swift += f'let {name}Recording = #"{data}"#\n'
files.append(('workbench/KnotrailWorkbench/LiveRecordings.swift', swift))
for name, text in files:
    path = Path(name)
    if '--write' in sys.argv:
        path.write_text(text)
    elif path.read_text() != text:
        sys.exit(f'{name} differs. Inspect the change before running scripts/live-tours.py --write.')
print(f'Verified {sum(map(len, recordings.values()))} live steps in separate processes.')
