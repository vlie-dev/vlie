//! verdict: kotlinc 2.5.0 reject h=811b3eb0d5b2d5ea ARGUMENT_TYPE_MISMATCH@13:13
interface Sink<T> {
    fun get(): T
    fun put(value: T)
}

fun <T> build(block: Sink<T>.() -> Unit): T = TODO()

fun wrongArgument() {
    build {
        put("text")
        get().length
        put(1)
     // ^^^^^^ K11003
    }
}
