//! tests: K08001 library-suspend-function-result
//! verdict: kotlinc 2.4.20 reject h=cf9c572d0c54081e INITIALIZER_TYPE_MISMATCH@23:33
// The metadata of the standard library writes `suspend () -> T` as the JVM
// function type, with a continuation parameter and the result `Any?`. A call
// sees the type its source declares, at any depth.
import kotlin.coroutines.Continuation
import kotlin.coroutines.createCoroutine
import kotlin.coroutines.startCoroutine

suspend fun load(): Int = 1

fun accepted(done: Continuation<Int>, text: Continuation<String>) {
    val block: suspend () -> Int = suspend { load() }
    block.startCoroutine(done)
    block.createCoroutine(done)
    suspend { "text" }.startCoroutine(text)
    val nested: suspend () -> (suspend () -> Int) = suspend { block }
    val numbers: Sequence<Int> = sequence { yield(1) }
}

fun inferred(block: suspend SequenceScope<Int>.() -> Unit) {
    val numbers: Sequence<Int> = sequence(block)
    val texts: Sequence<String> = sequence(block) //~ K08001
}
