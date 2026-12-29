//! verdict: kotlinc 2.4.20 reject h=590eff8eb1c5fea3 ARGUMENT_TYPE_MISMATCH@6:11
//! tests: K11003 member-argument-type-mismatch
class C {
    fun f(n: Int) {}
    fun g() {
        f("text")
     // ^^^^^^^^^ K11003
    }
}
