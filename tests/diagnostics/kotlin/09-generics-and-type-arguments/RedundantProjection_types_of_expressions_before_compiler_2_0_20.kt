//! language-version: 2.0
//! kotlin-compiler: 2.0.10
//! expect: none
//! verdict: kotlinc 2.0.10 accept h=f83d8ef0c34095d2 UNCHECKED_CAST@11:30 UNCHECKED_CAST@19:48
// This compiler checks the types that declarations state for themselves, and
// not those of expressions, receivers, bounds and getters.
class Source<out T>
class Sink<in T>
class Holder<T>(val value: Any?)

fun cast(value: Any) = value as? List<Source<out Int>>
fun argument() = emptyList<Source<out Int>>()
fun constructed() = Holder<Sink<in Int>>(null)
fun nullable() = null as Sink<in String>?
fun branch(value: List<Source<Int>>) = when (value) {
    is ArrayList<Source<out Int>> -> 1
    else -> 0
}
fun function(value: List<Source<Int>>) = value as? (Source<out Int>) -> Unit
fun Source<out Int>.receiver() {}
val getter get(): Source<out Int>? = null
