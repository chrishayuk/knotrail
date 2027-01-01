"""Disambiguate a deliberately underspecified computation by purchasing one consequence."""
from pathlib import Path
import json,os,subprocess
D=Path(os.environ['WORK'])
B=os.environ.get("BIND","/private/tmp/learn-bind-v1")
pin="f1e83aa7b9e8f6f60b2516fdd6bf789c41ddab1a3cc2c8b870239a1bf3857dc9"
def ask(name,op,ok=True,**kw):
 r=json.loads(subprocess.check_output([B,D/'library',D/name],input=json.dumps(dict(op=op,**kw)).encode()))
 assert r['ok']==ok,r
 return r
def sample(i,l,r):
 return dict(id=i,seq=[20*i+l,20*i,1,20*i+4,20*i+4+r],obs=[[[],l-4]])
a=[sample(i,0,0) for i in range(1,17)]
b=[sample(i,0,0) for i in range(17,25)]
def fit(name,f):
 m=ask(name,'fit',source=pin,fit=f,check=b,limit=2000000)
 assert ask(name,'read',pin=m['pin'])==m
 return m
x=fit('twins',a)
# Pool contains one uninformative observation, two partial contrasts, one full contrast.
pool=[sample(30+i,l,r) for i,(l,r) in enumerate([(0,0),(0,2),(1,0),(3,2)])]
def rows(data):return [dict(seq=s['seq'],query=[]) for s in data]
p=ask('twins','audit',pin=x['pin'],rows=rows(pool))
assert p['probe']==3 and p['rows'][0]['reason']=='agree'
assert all(r['answer'] is None and r['reason']=='split' for r in p['rows'][1:])
# Worlds share every prior label. The evaluator alone knows which consequence holds.
report=dict(before=x,quotes=p)
for k in [0,1]:
 def label(s):
  vals=s['seq']
  return vals[k]-vals[3+k]
 teach=pool[p['probe']].copy()
 teach['obs']=[[[],label(teach)]]
 fresh=[sample(i,5+i%7,1+i%3) for i in range(100,164)]
 name='world'+str(k)
 m=fit(name,a+[teach]);z=ask(name,'audit',pin=m['pin'],rows=rows(fresh))
 assert all(r['answer']==label(s) for r,s in zip(z['rows'],fresh))
 report[name]=dict(after=m,answer=label(teach),correct=len(fresh),work=z['audit'])
assert p==ask('twins','audit',pin=x['pin'],rows=rows(pool))
# Reject overlaps, malformed late labels, stale pins and incomplete search.
for key,opts in [('overlap',dict(check=a)),('limit',dict(limit=1))]:
 params=dict(fit=a,check=b,limit=2000000,source=pin);params.update(opts)
 report[key]=ask(key,'fit',False,**params)
 assert not (D/key).exists()
for key,opts in [('label',dict(labels=[1])),('cut',dict(cut=999999)),('pin',dict(pin='00'*32))]:
 params=dict(pin=x['pin'],rows=rows(pool));params.update(opts)
 report[key]=ask('twins','audit',False,**params)
(D/'ambiguity.json').write_text(json.dumps(report,indent=2,sort_keys=True)+'\n')
print(x['passed'],[r['pairs'] for r in p['rows']],m['passed'])
