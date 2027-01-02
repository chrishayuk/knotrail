//! Post-fit cross-check with widened integer intermediates and explicit bounds.
//! No graph, tree interpreter, examples, or rewrite codes are consumed here.
use serde_json::json;

fn narrow(x: i32) -> bool {
    (-128..128).contains(&x)
}
fn main() {
    let mut by_order = [0u64; 6];
    let mut patterns = [0u64; 8];
    let mut exceptional = vec![];
    let mut fuel_loss = 0u64;
    let mut outside = 0;
    let mut valid = 0;
    let mut cheap = 0u64;
    let mut old_ops = 0u64;
    let mut result_ops = 0u64;
    let mut early_ops = 0u64;
    let mut classes = [0u64; 12];
    let mut lost_case = None;
    let orders = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    for a in -128..128 {
        for b in -128..128 {
            for c in [-1, 1] {
                for d in -128..128 {
                    let sum = c + d;
                    let n = a * b * sum;
                    let ok = narrow(n);
                    let first = narrow(a * b) && narrow(a * b * c) && narrow(a * b * d) && ok;
                    let second = narrow(sum) && narrow(sum * b) && ok;
                    let third = narrow(sum) && narrow(sum * a) && ok;
                    assert_eq!(first || second || third, ok);
                    if ok {
                        valid += 1;
                        patterns[usize::from(first)
                            + 2 * usize::from(second)
                            + 4 * usize::from(third)] += 1;
                        if !first && !second {
                            exceptional.push([a, b, c, d]);
                        }
                    } else {
                        outside += 1
                    }
                    // Cost counts binary primitive attempts through refusal. First tree
                    // always recomputes a*b when its right subtree is reached.
                    let work = [
                        if !narrow(a * b) {
                            1
                        } else if !narrow(a * b * c) {
                            2
                        } else if !narrow(a * b * d) {
                            4
                        } else {
                            5
                        },
                        if !narrow(sum) {
                            1
                        } else if !narrow(sum * b) {
                            2
                        } else {
                            3
                        },
                        if !narrow(sum) {
                            1
                        } else if !narrow(sum * a) {
                            2
                        } else {
                            3
                        },
                    ];
                    let success = [first, second, third];
                    old_ops += work[0];
                    let mut best = 100;
                    for (j, order) in orders.iter().enumerate() {
                        let mut price = 0;
                        for &k in order {
                            price += work[k];
                            if success[k] {
                                break;
                            }
                        }
                        by_order[j] += price;
                        if j == 0 {
                            result_ops += price;
                            if ok {
                                classes[price as usize] += 1
                            }
                        }
                        if j == 5 {
                            early_ops += price;
                            if first && price > 5 {
                                fuel_loss += 1;
                                lost_case.get_or_insert([a, b, c, d]);
                            }
                        }
                        best = best.min(price);
                    }
                    cheap += best;
                }
            }
        }
    }
    println!(
        "{}",
        json!({"orders":orders,"cost":by_order,"valid":valid,"outside":outside,"support_bits":patterns,"old_ops":old_ops,"result_ops":result_ops,"early_ops":early_ops,"success_at_cost":classes,"hindsight":cheap,"residual":exceptional,"reversed_lost_at_five":fuel_loss,"case":lost_case})
    );
}
