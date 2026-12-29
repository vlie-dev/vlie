//! verdict: kotlinc 2.4.20 reject h=f8347cd44aed3af1 NON_VARARG_SPREAD@6:11 ARGUMENT_TYPE_MISMATCH@6:12
//! tests: K11008 on-member
class C {
    fun f(n: Int) {}
    fun g(xs: IntArray) {
        f(*xs)
       // ^^^ K11008
    }
}
