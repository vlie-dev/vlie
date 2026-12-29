//! tests: K21001 stdlib-in-place-lambda
//! expect: none
// A lambda a `callsInPlace` contract runs at least once, `also` or `run`,
// assigns before the call completes what it assigns on every completion.
fun viaAlso(): Int { val v: Int; 1.also { v = it }; return v }
fun viaRun(): Int { val v: Int; run { v = 2 }; return v }
class Outer { class Nested { fun f(): Int { val v: Int; 1.also { v = it }; return v } } }
