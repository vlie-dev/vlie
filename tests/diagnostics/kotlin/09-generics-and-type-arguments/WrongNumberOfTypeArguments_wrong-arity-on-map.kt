//! verdict: kotlinc 2.4.20 reject h=5d22eea2dd119e85 WRONG_NUMBER_OF_TYPE_ARGUMENTS@4:13
//! tests: K09002 wrong-arity-on-map
//! tests: K09002 binary-map-arity
fun f(m: Map<Int>) {}
         // ^^^^^ K09002
