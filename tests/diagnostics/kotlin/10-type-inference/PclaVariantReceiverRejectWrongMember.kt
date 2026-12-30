//! tests: K06004 pcla-variant-receiver-fixed-member
//! verdict: kotlinc 2.5.0 reject h=e37a3a47b34d804b UNRESOLVED_REFERENCE@8:19 UNRESOLVED_REFERENCE@15:19
interface Producer<out T> { fun get(): T }
fun <T> produce(block: Producer<T>.() -> Unit): T = TODO()
fun Producer<Int>.numbers() {}
fun upperBound(): Int {
    val result = produce { numbers() }
    return result.length //~ K06004
}
interface Consumer<in T> { fun put(value: T) }
fun <T> consume(block: Consumer<T>.() -> Unit): T = TODO()
fun Consumer<Int>.numbers() {}
fun lowerBound(): Int {
    val result = consume { numbers() }
    return result.length //~ K06004
}
