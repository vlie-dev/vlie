//! verdict: kotlinc 2.4.20 accept h=b973b9e2e69ecfc1
//! tests: K09018 invariant-parameter
//! expect: none
class Invariant<T>
fun f(x: Invariant<out String>) {}
