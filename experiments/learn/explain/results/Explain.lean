import Init

theorem original (x y : Int) : ((((x * x) * (x * x)) + ((x * x) * y)) + (y * (y * y))) = ((y * (y * y)) + (x * ((x * y) + (x * (x * x))))) := by
  calc
    ((((x * x) * (x * x)) + ((x * x) * y)) + (y * (y * y))) = ((y * (y * y)) + (((x * x) * (x * x)) + ((x * x) * y))) := (Int.add_comm (((x * x) * (x * x)) + ((x * x) * y)) (y * (y * y)))
    _ = ((y * (y * y)) + (((x * x) * y) + ((x * x) * (x * x)))) := congrArg (fun focus : Int => ((y * (y * y)) + focus)) (Int.add_comm ((x * x) * (x * x)) ((x * x) * y))
    _ = ((y * (y * y)) + ((x * x) * (y + (x * x)))) := congrArg (fun focus : Int => ((y * (y * y)) + focus)) (Int.mul_add (x * x) y (x * x)).symm
    _ = ((y * (y * y)) + (x * (x * (y + (x * x))))) := congrArg (fun focus : Int => ((y * (y * y)) + focus)) (Int.mul_assoc x x (y + (x * x)))
    _ = ((y * (y * y)) + (x * ((x * y) + (x * (x * x))))) := congrArg (fun focus : Int => ((y * (y * y)) + (x * focus))) (Int.mul_add x y (x * x))
#print axioms original

theorem learned (r0 r1 r2 r5 : Int) : (((r0 * r1) * r2) + ((r0 * r1) * r5)) = (r0 * ((r1 * r5) + (r1 * r2))) := by
  calc
    (((r0 * r1) * r2) + ((r0 * r1) * r5)) = (((r0 * r1) * r5) + ((r0 * r1) * r2)) := (Int.add_comm ((r0 * r1) * r2) ((r0 * r1) * r5))
    _ = ((r0 * r1) * (r5 + r2)) := (Int.mul_add (r0 * r1) r5 r2).symm
    _ = (r0 * (r1 * (r5 + r2))) := (Int.mul_assoc r0 r1 (r5 + r2))
    _ = (r0 * ((r1 * r5) + (r1 * r2))) := congrArg (fun focus : Int => (r0 * focus)) (Int.mul_add r1 r5 r2)
#print axioms learned

theorem composed (p0 p1 p2 p3 r0 r1 r2 r5 : Int) : ((((r0 * r1) * r2) + ((r0 * r1) * r5)) + (((p0 * p1) * p2) + ((p0 * p1) * p3))) = ((r0 * ((r1 * r5) + (r1 * r2))) + (p0 * ((p1 * p3) + (p1 * p2)))) := by
  calc
    ((((r0 * r1) * r2) + ((r0 * r1) * r5)) + (((p0 * p1) * p2) + ((p0 * p1) * p3))) = ((((r0 * r1) * r5) + ((r0 * r1) * r2)) + (((p0 * p1) * p2) + ((p0 * p1) * p3))) := congrArg (fun focus : Int => (focus + (((p0 * p1) * p2) + ((p0 * p1) * p3)))) (Int.add_comm ((r0 * r1) * r2) ((r0 * r1) * r5))
    _ = (((r0 * r1) * (r5 + r2)) + (((p0 * p1) * p2) + ((p0 * p1) * p3))) := congrArg (fun focus : Int => (focus + (((p0 * p1) * p2) + ((p0 * p1) * p3)))) (Int.mul_add (r0 * r1) r5 r2).symm
    _ = ((r0 * (r1 * (r5 + r2))) + (((p0 * p1) * p2) + ((p0 * p1) * p3))) := congrArg (fun focus : Int => (focus + (((p0 * p1) * p2) + ((p0 * p1) * p3)))) (Int.mul_assoc r0 r1 (r5 + r2))
    _ = ((r0 * ((r1 * r5) + (r1 * r2))) + (((p0 * p1) * p2) + ((p0 * p1) * p3))) := congrArg (fun focus : Int => ((r0 * focus) + (((p0 * p1) * p2) + ((p0 * p1) * p3)))) (Int.mul_add r1 r5 r2)
    _ = ((r0 * ((r1 * r5) + (r1 * r2))) + (((p0 * p1) * p3) + ((p0 * p1) * p2))) := congrArg (fun focus : Int => ((r0 * ((r1 * r5) + (r1 * r2))) + focus)) (Int.add_comm ((p0 * p1) * p2) ((p0 * p1) * p3))
    _ = ((r0 * ((r1 * r5) + (r1 * r2))) + ((p0 * p1) * (p3 + p2))) := congrArg (fun focus : Int => ((r0 * ((r1 * r5) + (r1 * r2))) + focus)) (Int.mul_add (p0 * p1) p3 p2).symm
    _ = ((r0 * ((r1 * r5) + (r1 * r2))) + (p0 * (p1 * (p3 + p2)))) := congrArg (fun focus : Int => ((r0 * ((r1 * r5) + (r1 * r2))) + focus)) (Int.mul_assoc p0 p1 (p3 + p2))
    _ = ((r0 * ((r1 * r5) + (r1 * r2))) + (p0 * ((p1 * p3) + (p1 * p2)))) := congrArg (fun focus : Int => ((r0 * ((r1 * r5) + (r1 * r2))) + (p0 * focus))) (Int.mul_add p1 p3 p2)
#print axioms composed

-- Composition using the acquired lemma itself, in two distinct positions.
theorem reuse (a b c d e f g h : Int) :
  ((a*b)*c+(a*b)*d)+((e*f)*g+(e*f)*h) =
  a*(b*d+b*c) + e*(f*h+f*g) := by
  exact Eq.trans
    (congrArg (fun x : Int => x + ((e*f)*g+(e*f)*h)) (learned a b c d))
    (congrArg (fun y : Int => a*(b*d+b*c) + y) (learned e f g h))
#print axioms reuse
