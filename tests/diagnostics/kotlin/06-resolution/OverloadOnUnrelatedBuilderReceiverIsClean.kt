//! expect: none
//! verdict: kotlinc 2.5.0 accept h=eb0414c412da14d7
interface Sink<T> {
    fun add(item: T)
}

interface Holder<T>

fun <T> inspect(x: Holder<T>): Int = 1

fun <T> inspect(x: Sink<T>): String = ""

fun <T> build(block: Sink<T>.() -> Unit): List<T> = TODO()

fun use() {
    build {
        add(1)
        val text: String = inspect(this)
    }
}
