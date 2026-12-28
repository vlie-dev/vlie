package p

fun <T> fresh(): MutableList<T> = mutableListOf()
fun <T> nested(block: (T) -> Int): MutableList<T> = mutableListOf()
fun <T> fill(items: MutableList<T>, value: () -> T): T = value()
fun <T> combine(consume: (T) -> Int, produce: () -> T): Int = consume(produce())
fun <T> transform(value: T, block: (T) -> Int): Int = block(value)
fun <T> fromFactories(list: () -> MutableList<T>, item: () -> T): T = item()
fun <T> receiver(consume: T.() -> Int, produce: () -> T): Int = produce().consume()

fun test() {
    val inferred = fill(fresh()) { "text" }
    val fromNested = fill(nested { it.length }) { "text" }
    val fromLambda = combine({ it.length }, { "text" })
    val fromResult = fromFactories({ fresh() }) { "text" }
    val fromLabeledReturn = fromFactories({ return@fromFactories fresh() }) { "text" }
    val fromReceiver = receiver({ length }, { "text" })
    val fromSibling = transform("text") { it.length }
}
