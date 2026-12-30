//! verdict: kotlinc 2.4.20 accept h=83c63463c625e91a
//! tests: K06011 library-extension-array-bound-receiver
//! expect: none
// A library extension whose receiver is its own type parameter bounded by an
// array type, `C : Array<*>` of `ifEmpty`, is no candidate for a class, so a
// `String`, a collection or a map selects its own overload.
fun text(a: String, b: String): String = a.ifEmpty { b }
fun list(a: List<Int>): List<Int> = a.ifEmpty { listOf(1) }
fun array(a: Array<String>): Array<String> = a.ifEmpty { arrayOf("x") }
fun map(a: Map<String, Int>): Map<String, Int> = a.ifEmpty { mapOf("a" to 1) }
class Outer { class Nested { fun text(a: String, b: String): String = a.ifEmpty { b } } }
