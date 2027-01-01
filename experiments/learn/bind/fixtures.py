import itertools,random
# Placeholders are scorer variables. Each row maps to opaque, non-overlapping token IDs.
frames=['A gave B the C','B received the C from A','the C was given to B by A','A handed the C over to B']
swaps=['A gave the C to B','from A B received the C','by A the C was given to B','A handed B the C over']
padding=['really','quietly','just','yesterday']
words=sorted(set(' '.join(frames+swaps).split())|set(padding)|{'passed'})
tokens=dict(zip(words,random.Random(78).sample(range(100,500),len(words))))
def make(seed,n,math=False,variant='normal',reverse=False):
 out=[]
 for f in range(2 if math else 4):
  for i in range(n):
   uid=seed*1000+f*100+i
   r=random.Random(uid)
   a,b,c,d,h=r.sample(range(uid*100,uid*100+100),5)
   if math:
    pattern=['A gave B','B received A'][f]
   else:pattern=(swaps if variant=='alternate' else frames)[f]
   values=dict(A=a,B=b,C=c)
   order=list(pattern.split())
   if variant=='alias':
    order=[('passed' if t in ['gave','received','given','handed'] else t) for t in order]
   stream=[]
   for t in order:
    if i and variant!='clean':
     count=r.randrange(4 if variant!='long' else 5)
     if variant=='long':count+=4
     stream.extend(tokens[r.choice(padding)] for j in range(count))
    if variant=='novel' and t in values:stream.append(uid*100+300+jump(t))
    stream.append(values[t] if t in values else tokens[t])
    if variant=='double' and t in ['gave','received','given','handed']:stream.append(tokens[t])
   if variant=='decoy':stream=[d,h,d]+stream+[h,d,h]
   if variant=='splice':stream=[d,tokens['gave'],h,tokens['the'],c]+stream
   if math:obs=[[[],a-b]]
   else:
    universe=[a,b,c,d,h];r.shuffle(universe)
    obs=[[[p,q],int(q==c)*(int(p==b)-int(p==a))] for p,q in itertools.product(universe,repeat=2)]
   if reverse:obs=[[q,-z] for q,z in obs]
   out.append(dict(id=uid,seq=stream,obs=obs,f=f,values=values,sample=i==0))
 return out
def jump(t):return 100*'ABC'.index(t)
