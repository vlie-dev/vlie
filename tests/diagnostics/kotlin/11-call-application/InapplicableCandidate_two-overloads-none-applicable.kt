//! verdict: kotlinc 2.4.20 reject h=962ef96958a99dcb ARGUMENT_TYPE_MISMATCH@7:11
//! tests: K11003 two-overloads-none-applicable
class C {
    fun f(n: Int) {}
    fun f(n: Int, m: Int) {}
    fun g() {
        f("text")
     // ^^^^^^^^^ K11003
    }
}
