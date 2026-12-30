//! tests: K10003 ordinary-comparable-bound-does-not-inform
//! verdict: kotlinc 2.5.0 reject h=c47c5251692a6fb2 CANNOT_INFER_PARAMETER_TYPE@6:5
class Ordinary<T : Comparable<T>>

fun test() {
    Ordinary()
    //~^ K10003 ordinary-comparable-bound-does-not-inform
}
