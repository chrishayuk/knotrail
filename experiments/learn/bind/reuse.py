"""Additional controlled task on new, disjoint origins, after inspection of the first stage."""
import json,shutil,subprocess,os
from fixtures import make,tokens
from pathlib import Path
D=Path(os.environ["WORK"])
shutil.copyfile(D/'words',D/'fork')
m=json.load(open(D/'models.json'))['words']
def ask(op,ok=True,child=True,**args):
 exe=os.environ['CHILD'] if child else os.environ['BIND']
 r=json.loads(subprocess.check_output([exe,D/'library',D/'fork'],input=json.dumps(dict(op=op,**args)).encode()))
 assert r['ok']==ok,str(r)[:300]
 return r
def new(seed,n,variant='normal'):
 result=[]
 for s in make(seed,n,variant=variant):
  # One when the second queried entity carries the first newly received item.
  obs=[[[q,p],int(y==1)] for (p,q),y in s['obs']]
  result.append(dict(id=s['id'],seq=s['seq'],obs=obs))
 return result
a=new(38201,4); b=new(38202,2)
config=dict(parent=m['pin'],fit=a,check=b)
report={}
report['denied']=ask('fit',False,permit_research_reuse=False,**config)
report['overlap']=ask('fit',False,permit_research_reuse=True,fit=new(38001,4),check=b,parent=m['pin'])
z=ask('fit',permit_research_reuse=True,**config)
assert z==ask('read',pin=z['pin'])
report['model']=z
def score(tag,stories,**opts):
 r=dict(correct=0,wrong=0,missing=0,visits=0,exact=0)
 for i in range(0,len(stories),32):
  batch=stories[i:i+32]
  rows=[dict(seq=s['seq'],query=q) for s in batch for q,y in s['obs']]
  p=ask('audit',pin=z['pin'],rows=rows,**opts)
  r['visits']+=p['audit']['visits']
  it=iter(p['answers'])
  for s in batch:
   vals=[next(it) for _ in s['obs']]
   r['exact']+=int(vals==[v for _,v in s['obs']])
   for v,(_,y) in zip(vals,s['obs']):
    r['missing' if v is None else 'correct' if y==v else 'wrong']+=1
 report[tag]=r
fresh=new(38203,64)
score('fresh',fresh)
score('novel',new(38203,64,'novel'))
score('scope',fresh,cut=z['scope'])
score('select',fresh,cut=m['alternatives'][0]['reads'][0])
score('subtraction',fresh,cut=m['defs'][1])
score('restore',fresh)
assert report['fresh']==report['restore']
assert ask('read',child=False,pin=m['pin'])==m
print(json.dumps(report,indent=2,sort_keys=True))
