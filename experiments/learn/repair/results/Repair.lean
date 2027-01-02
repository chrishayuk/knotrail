import Init

theorem retry1 (a b c d : Int) : (((a * b) * c) + ((a * b) * d)) = (a * (b * (d + c))) := by
  calc
    (((a * b) * c) + ((a * b) * d)) = (((a * b) * d) + ((a * b) * c)) := (Int.add_comm ((a * b) * c) ((a * b) * d))
    _ = ((a * b) * (d + c)) := (Int.mul_add (a * b) d c).symm
    _ = (a * (b * (d + c))) := (Int.mul_assoc a b (d + c))
#print axioms retry1

theorem retry2 (a b c d : Int) : (((a * b) * c) + ((a * b) * d)) = (((c + d) * a) * b) := by
  calc
    (((a * b) * c) + ((a * b) * d)) = ((a * b) * (c + d)) := (Int.mul_add (a * b) c d).symm
    _ = ((c + d) * (a * b)) := (Int.mul_comm (a * b) (c + d))
    _ = (((c + d) * a) * b) := (Int.mul_assoc (c + d) a b).symm
#print axioms retry2


def byte (n : Int) : Option Int :=
  if -128 ≤ n ∧ n ≤ 127 then some n else none

def initial (a b c d : Int) : Option Int := do
  let ab ← byte (a*b)
  let left ← byte (ab*c)
  let right ← byte (ab*d)
  byte (left+right)

def checkOne (a b c d : Int) : Option Int := do
  let dc ← byte (d+c)
  let bdc ← byte (b*dc)
  byte (a*bdc)

def checkTwo (a b c d : Int) : Option Int := do
  let cd ← byte (c+d)
  let cda ← byte (cd*a)
  byte (cda*b)

theorem overflowWitness :
    initial 1 (-16) 1 (-8) = none ∧
    checkOne 1 (-16) 1 (-8) = some 112 := by decide

theorem boundaryWitness :
    initial (-1) (-128) (-1) 0 = none ∧
    checkOne (-1) (-128) (-1) 0 = none ∧
    checkTwo (-1) (-128) (-1) 0 = some (-128) := by decide

#print axioms overflowWitness
#print axioms boundaryWitness
