//! tests: K08001 lambda-unit-coercion
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=877f550be2882857 UNUSED_EXPRESSION@11:28
fun run(block: () -> Unit) = block()

fun <T> each(x: T, block: (T) -> Unit): T {
    block(x)
    return x
}

val stored: () -> Unit = { 1 }

fun use(sink: MutableList<Int>) {
    run { sink.add(1) }
    each("a") { it.length }
    listOf(1, 2).forEach { sink.add(it) }
}
