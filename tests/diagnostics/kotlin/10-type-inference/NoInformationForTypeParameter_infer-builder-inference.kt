//! verdict: kotlinc 2.4.20 accept h=a3af6e821e98918a
//! tests: K10003 infer-builder-inference
//! expect: none
// Demonstrates builder inference (PCLA) where the type parameter is resolved
// from context (expected type annotation).

class Builder<T> {
    private val items = mutableListOf<T>()
    fun add(item: T) { items.add(item) }
    fun build(): List<T> = items
}

fun <T> buildWith(block: Builder<T>.() -> Unit): List<T> {
    val b = Builder<T>()
    b.block()
    return b.build()
}

// Context-driven inference: expected type annotation provides T = String.
fun contextDriven(): List<String> {
    return buildWith { }
}
