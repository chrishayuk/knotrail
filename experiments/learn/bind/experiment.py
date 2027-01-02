"""Generated, consequence-only development. The Python side generates and scores, Rust fits and executes."""
from pathlib import Path
from collections import Counter
import random,itertools,json,os,shutil,subprocess,time,resource,hashlib
D=Path(os.environ['WORK'])
bin=Path(os.environ.get('BIND','/private/tmp/learn-bind-v1'))
pin="f1e83aa7b9e8f6f60b2516fdd6bf789c41ddab1a3cc2c8b870239a1bf3857dc9"
assert hashlib.sha256(bin.read_bytes()).hexdigest()=="c7fa65ef696e99324282c92dae4f1675109ceead5d556dbd546a6aa098894abc"
shutil.copyfile(os.environ['LIB'],D/'library')
book={};models={};cost=[];result={};fixtures={}
def ask(name,op,ok=True,**args):
 t=time.perf_counter()
 x=json.loads(subprocess.check_output([bin,D/'library',D/name],input=json.dumps(dict(op=op,**args)).encode()))
 cost.append([name,op,time.perf_counter()-t])
 assert x['ok']==ok,str(x)[:180]
 return x
def fit(name,train,review,raw=False):
 # Omit all scorer-only fields including frame, hidden endpoints and style.
 def wire(s):return {k:s[k] for k in ['id','seq','obs']}
 args=dict(source=pin,fit=list(map(wire,train)),check=list(map(wire,review)),raw=raw,limit=2000000)
 fixtures[name]=args
 z=ask(name,'fit',**args)
 assert ask(name,'read',pin=z['pin'])==z
 models[name]=z
 book[name]={k:z[k] for k in ['pin','matches','passed','recheck','work']}
 book[name]['bytes']=(D/name).stat().st_size
 return z
def audit(name,rows,**args):
 return ask(name,'audit',pin=models[name]['pin'],rows=rows,**args)
def assess(name,tag,stories,**args):
 hist=Counter(); work=Counter(); allout=[]; inferences=[]
 for start in range(0,len(stories),32):
  batch=stories[start:start+32]
  rows=[dict(seq=s['seq'],query=q) for s in batch for q,_ in s['obs']]
  resp=audit(name,rows,**args)
  work.update(resp['audit'])
  it=iter(resp['rows'])
  for s in batch:
   pred=[next(it) for _ in s['obs']]
   y=[y for q,y in s['obs']]
   a=[p['answer'] for p in pred]
   hist['episodes']+=1
   hist['exact']+=int(a==y)
   hist['any_error']+=int(any(u is not None and u!=v for u,v in zip(a,y)))
   hist['any_abstain']+=int(None in a)
   hist['fully_abstained']+=int(all(u is None for u in a))
   hist['nonzero_recovered']+=sum(u==v and v!=0 for u,v in zip(a,y))
   hist['nonzero']+=sum(v!=0 for v in y)
   hist['wrong']+=sum(u!=v and u is not None for u,v in zip(a,y))
   hist.update(p['reason'] for p in pred)
   allout.append(a)
   if s.get('sample'):inferences.append(dict(seq=s['seq'],query=s['obs'][0][0],response=pred[0]))
  assert next(it,None) is None
 result[tag]=dict(hist,work=dict(work),model=name,examples=inferences,hash=hashlib.sha256(json.dumps(allout).encode()).hexdigest())
 return allout

from fixtures import make,tokens
# Freeze models without constructing any evaluation observations.
for math in [False,True]:
 key='math' if math else 'words'
 seed=38101 if math else 38001
 a,b=make(seed,16,math),make(seed+1,8,math)
 fit(key,a,b)
 fit(key+'-raw',a,b,True)
 fit(key+'-reversed',make(seed,16,math,reverse=True),make(seed+1,8,math,reverse=True))
 if not math:
  for f in range(4):
   fit('omit'+str(f),[s for s in a if s['f']!=f],[s for s in b if s['f']!=f])
(D/'frozen.json').write_text(json.dumps(models,indent=2,sort_keys=True))
print('frozen',[(k,m['matches'],m['passed']) for k,m in models.items()],flush=True)
# Prespecified exact-address comparator and supplied interpreter. The latter knows each layout,
# the recurrence vocabulary and the meaning of the offsets.
def controls(train,test,math):
 fixed={s['f']:[s['seq'].index(v) for k,v in s['values'].items() if not(math and k=='C')] for s in train if s['sample']}
 layouts={s['f']:[sorted(s['seq'].index(x) for z,x in s['values'].items() if z!='C' or not math).index(j) for j in fixed[s['f']]] for s in train if s['sample']}
 n=Counter()
 for s in test:
  for mode in ['absolute','specialised']:
   seq=s['seq'] if mode=='absolute' else [u for u in s['seq'] if u not in tokens.values()]
   k=fixed if mode=='absolute' else layouts
   v=[seq[i] for i in k[s['f']]]
   if math:correct=v[0]-v[1]==s['obs'][0][1]
   else:correct=all(int(q==v[2])*(int(p==v[1])-int(p==v[0]))==t for (p,q),t in s['obs'])
   n[mode]+=correct
 return dict(n)
for math in [False,True]:
 key='math' if math else 'words'
 seed=38103 if math else 38003
 test=make(seed,64,math)
 result[key+'_controls']=controls(make(seed-2,16,math),test,math)
 original=assess(key,key,test)
 assess(key+'-raw',key+'_raw',test)
 assess(key,key+'_silent_reversal',make(seed,64,math,reverse=True))
 assess(key+'-reversed',key+'_retaught',make(seed,64,math,reverse=True))
 for variant in ['clean','long','decoy','double','alias','novel','splice']+([] if math else ['alternate']):
  assess(key,key+'_'+variant,make(seed,64,math,variant))
 if not math:
  for f in range(4):assess('omit'+str(f),'withheld'+str(f),[s for s in test if s['f']==f])
 m=models[key]
 if m['passed']:
  read=next(z['reads'][0] for z in m['alternatives'] if z['ok'])
  assess(key,key+'_read_cut',test,cut=read)
  assess(key,key+'_source_cut',test,cut=m['defs'][1])
  assert assess(key,key+'_restore',test)==original
for name,obj in [('models',models),('fixtures',fixtures),('summary',dict(search=book,results=result,tokens=tokens)),('cost',cost)]:
 (D/(name+'.json')).write_text(json.dumps(obj,indent=2,sort_keys=True)+'\n')
