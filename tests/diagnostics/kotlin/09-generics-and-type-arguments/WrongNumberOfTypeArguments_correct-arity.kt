//! verdict: kotlinc 2.4.20 accept h=d65cc6c24e88e0ce
//! tests: K09002 correct-arity
//! expect: none
class Box<T>

fun f(l: List<Int>, m: Map<Int, String>, b: Box<Int>) {}
