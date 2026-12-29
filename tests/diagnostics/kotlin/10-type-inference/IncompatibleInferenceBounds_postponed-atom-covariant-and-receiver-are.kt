//! tests: K10004 postponed-atom-covariant-and-receiver-are
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=7e607b7759d6281d
fun <T> fromInput(block: (T) -> Unit): List<T> = emptyList()
fun <T> accept(items: List<T>): T = items.first()
fun <T> withReceiver(body: MutableList<T>.() -> Int, produce: () -> T): Int = mutableListOf(produce()).body()
fun test(): Int {
    val covariant = accept(fromInput { s: String -> })
    val receiver = withReceiver({ first().length }, { "text" })
    return covariant.length + receiver
}
