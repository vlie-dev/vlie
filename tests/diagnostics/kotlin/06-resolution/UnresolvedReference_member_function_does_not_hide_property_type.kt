//! tests: K06004 member-function-does-not-hide-property-type
//! verdict: kotlinc 2.4.20 reject h=1b430db633418a11 UNRESOLVED_REFERENCE@8:20
val size: Int = 1

class T {
    fun size(): String = ""

    fun f() = size.isEmpty()
//            ^^^^^^^ K06004
}
