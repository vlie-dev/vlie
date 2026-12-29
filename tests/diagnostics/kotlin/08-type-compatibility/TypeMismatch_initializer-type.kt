//! verdict: kotlinc 2.4.20 reject h=9088e22a5afcbaa6 INITIALIZER_TYPE_MISMATCH@12:16
// An expression of type `Nothing` stands wherever a value is expected, and adds
// nothing to the type of a branch beside it.
fun fail(): Nothing = throw Exception()
fun intFromError() { val a: Int = error("") }
fun intFromFail() { val b: Int = fail() }
fun stringFromElvis(c: String?) { val d: String = c ?: error("") }
fun intFromElvis(c: String?) { val e: Int = c?.length ?: fail() }
fun intFromBranch(c: String?) { val f: Int = if (c == null) error("") else 1 }
fun nullableFromFail() { val g: String? = fail() }
fun mismatches(c: String?) {
    val a: Int = c ?: fail()
              // ^^^^^^^^^^^ K08001 initializer-type
}
