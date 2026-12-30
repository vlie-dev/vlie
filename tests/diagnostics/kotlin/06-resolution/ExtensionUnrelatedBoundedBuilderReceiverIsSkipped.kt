//! expect: none
//! verdict: kotlinc 2.5.0 accept h=2ea2166791aea373
interface Sink<T> {
    fun add(item: T)
}

interface Holder<T>

val <T : Holder<*>> T.label: Int get() = 1

val label: String = ""

fun <T> build(block: Sink<T>.() -> Unit): List<T> = TODO()

fun unrelatedReceiver() {
    build {
        add(1)
        val text: String = label
    }
}
