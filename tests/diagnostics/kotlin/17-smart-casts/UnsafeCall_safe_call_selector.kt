//! expect: none
//! verdict: kotlinc 2.4.20 accept h=da2818a11beab81a
//! tests: K12004 safe-call-selector
// The selector of a safe call `x?.f(..)` runs only when `x` isn't null: its
// arguments and its lambda read `x` as non-null, and `(x as? Sub)?.let` sees
// `x` as `Sub`.
open class Base
class Sub : Base() {
    fun only(): Int = 1
}

fun takeString(s: String): Int = s.length

class Box(val name: String?)

fun let(x: String?): Int? = x?.let { x.length }
fun run(x: String?): Int? = x?.run { x.length + length }
fun also(x: String?) {
    x?.also { println(x.length) }
}
fun arguments(x: String?): Int? = x?.compareTo(x.lowercase())
fun member(b: Box): Int? = b.name?.let { takeString(b.name) }
fun safeCast(x: Base): Int? = (x as? Sub)?.let { x.only() }
