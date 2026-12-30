//! expect: none
//! verdict: kotlinc 2.5.0 accept h=284c040f49eeacbd
interface Sink<T> {
    fun add(item: T)
}

class Coroutines(val coroutineContext: String)

class Root(val coroutines: Coroutines)

fun <T> build(block: Sink<T>.() -> Unit): List<T> = TODO()

fun shadowed(kotlin: Root) {
    build {
        add(1)
        val text: String = kotlin.coroutines.coroutineContext
    }
}
