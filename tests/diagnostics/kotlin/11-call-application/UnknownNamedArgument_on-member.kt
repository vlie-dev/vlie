//! verdict: kotlinc 2.4.20 reject h=4bdc5a1d5dd8eca5 NO_VALUE_FOR_PARAMETER@6:9 NAMED_PARAMETER_NOT_FOUND@6:11
//! tests: K11004 on-member
class C {
    fun f(a: Int) {}
    fun g() {
        f(c = 1)
           // ^ K11004
    }
}
