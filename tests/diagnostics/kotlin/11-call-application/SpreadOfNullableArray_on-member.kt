//! verdict: kotlinc 2.4.20 reject h=4f53c5558a8a1316 SPREAD_OF_NULLABLE@6:11 ARGUMENT_TYPE_MISMATCH@6:12
//! tests: K11009 on-member
class C {
    fun f(vararg n: Int) {}
    fun g(xs: IntArray?) {
        f(*xs)
        // ^^ K11009
    }
}
