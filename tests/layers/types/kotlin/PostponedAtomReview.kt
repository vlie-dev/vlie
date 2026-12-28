package p

fun <T> fromInput(block: (T) -> Unit): List<T> = emptyList()
fun <T> accept(items: List<T>): T = items.first()
fun <T> withReceiver(body: MutableList<T>.() -> Int, produce: () -> T): Int = mutableListOf(produce()).body()

fun test(): Int {
    val covariant = accept(fromInput { s: String -> })
    val receiver = withReceiver({ first().length }, { "text" })
    return covariant.length + receiver
}
