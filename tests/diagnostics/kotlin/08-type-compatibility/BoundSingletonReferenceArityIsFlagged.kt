//! verdict: kotlinc 2.4.20 reject h=84f0e742a7f13fed INITIALIZER_TYPE_MISMATCH@7:39
object Rules {
    fun accepts(): Boolean = true
}

fun test() {
    val predicate: (Rules) -> Boolean = Rules::accepts //~ K08001
}
