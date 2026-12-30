//! verdict: kotlinc 2.4.20 reject h=98f20147ffdcc448 NO_VALUE_FOR_PARAMETER@6:9 ARGUMENT_PASSED_TWICE@6:18
//! tests: K11005 on-member
class C {
    fun f(a: Int, b: Int) {}
    fun g() {
        f(b = 1, b = 2)
                  // ^ K11005
    }
}
