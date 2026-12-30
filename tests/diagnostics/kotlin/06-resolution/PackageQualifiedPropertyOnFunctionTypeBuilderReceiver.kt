//! expect: none
//! verdict: kotlinc 2.5.0 accept h=13d4cfbd5a0731e2
fun <T> build(block: suspend (() -> T).() -> Unit): List<T> = TODO()

fun take(value: Int) {}

fun inside() {
    build {
        take(invoke())
        val context: kotlin.coroutines.CoroutineContext = kotlin.coroutines.coroutineContext
        val half: Double = kotlin.math.PI
    }
}
