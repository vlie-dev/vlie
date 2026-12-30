//! tests: K08001 bound-singleton-reference-arity
//! verdict: kotlinc 2.5.0 reject h=84f0e742a7f13fed INITIALIZER_TYPE_MISMATCH@8:48
object Rules {
    fun accepts(): Boolean = true
}

fun test() {
    val predicate: (Rules) -> Boolean = Rules::accepts //~ K08001
}
