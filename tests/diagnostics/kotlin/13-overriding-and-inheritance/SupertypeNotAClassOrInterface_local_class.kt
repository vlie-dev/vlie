//! tests: K13015 local-class
//! tests: K13015 local-class-declared-later
//! verdict: kotlinc 2.5.0 reject h=58ec87d6a47e79a2 SUPERTYPE_NOT_A_CLASS_OR_INTERFACE@10:21
fun <T> hidden() {
    open class T
    class Derived : T()
}

fun <T> declaredLater() {
    class Derived : T() //~ K13015 local-class-declared-later
    open class T
}
