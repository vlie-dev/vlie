//! verdict: kotlinc 2.4.20 accept h=d441206c12f3305d
//! tests: K10002 object-expression-member-nothing-body
//! expect: none
// A member of the object an expression body returns has a body of its own,
// whose returns say nothing about the enclosing function's implicit type.
interface Source<T> { fun read(input: String): T? }
fun <T, R> Source<T>.map(transform: (T) -> R) = object : Source<R> {
    override fun read(input: String): R? {
        val value = this@map.read(input) ?: return null
        return transform(value)
    }
}
fun other() = object { fun z(): Int = throw IllegalStateException() }
