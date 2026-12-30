//! tests: K10003 postponed-call-atoms-are
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=44c016174392c4ca
// The result of a lambda constrains an otherwise unconstrained nested call.
fun <T> fresh(): MutableList<T> = mutableListOf()
fun <T> nested(block: (T) -> Int): MutableList<T> = mutableListOf()
fun <T> fill(items: MutableList<T>, value: () -> T): T = value().also { items.add(it) }
fun <T> transform(value: T, block: (T) -> Int): Int = block(value)
fun <T> combine(consume: (T) -> Int, produce: () -> T): Int = consume(produce())
fun <T> fromFactories(list: () -> MutableList<T>, item: () -> T): T = item().also { list().add(it) }
fun <T> receiver(consume: T.() -> Int, produce: () -> T): Int = produce().consume()

fun test(): Int {
    val inferred = fill(fresh()) { "text" }
    val fromNested = fill(nested { it.length }) { "text" }
    val fromSibling = transform("text") { it.length }
    val fromLambda = combine({ it.length }, { "text" })
    val fromResult = fromFactories({ fresh() }) { "text" }
    val fromLabeledReturn = fromFactories({ return@fromFactories fresh() }) { "text" }
    val fromReceiver = receiver({ length }, { "text" })
    return inferred.length + fromNested.length + fromSibling + fromLambda +
        fromResult.length + fromLabeledReturn.length + fromReceiver
}
