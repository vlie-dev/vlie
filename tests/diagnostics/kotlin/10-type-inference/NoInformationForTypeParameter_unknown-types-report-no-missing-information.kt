//! verdict: kotlinc 2.4.20 accept h=e57d79c89b4d791a
//! tests: K10003 unknown-types-report-no-missing-information
//! expect: none
// A type parameter whose argument's type isn't known, and a lambda of a call
// on such a value, get no report of their own.
class Companion { companion object { val p: Int = 1 } }
fun String.extension(): Int = 1
fun <T> id(x: T) = x
fun nullableKey(map: Map<String, Int>, key: String?): Int? = map[key]?.let { x -> x + 1 }
fun first(x: Int?, y: Int = 1) {}
fun second() {}
fun references() {
    val a = id(String::extension)
    val b = id(String::length)
    val c = id(Companion.Companion::p)
    val d = mapOf("a" to ::first, "b" to ::second)
    val e = listOf(::first, ::second)
}
