//! verdict: kotlinc 2.5.0 reject h=86bd689e8b2d13b6 ARGUMENT_TYPE_MISMATCH@13:13 ARGUMENT_TYPE_MISMATCH@22:13 ARGUMENT_TYPE_MISMATCH@29:13 ARGUMENT_TYPE_MISMATCH@36:13 ARGUMENT_TYPE_MISMATCH@43:13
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

fun operatorReceiver() {
    build {
        put("text")
        get() + "!"
        put(1) //~ K11003
    }
}
fun indexReceiver() {
    build {
        put("text")
        get()[0]
        put(1) //~ K11003
    }
}
fun iterationReceiver() {
    build {
        put("text")
        for (c in get()) { c.code }
        put(1) //~ K11003
    }
}
fun containmentReceiver() {
    build {
        put("text")
        't' in get()
        put(1) //~ K11003
    }
}
