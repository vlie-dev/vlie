//! tests: K10008 pcla-fixed-or-non-receiver
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=d88a34eebd59bcb4 REDUNDANT_CALL_OF_CONVERSION_METHOD@17:23 RETURN_VALUE_NOT_USED_COERCION@20:15 SENSELESS_COMPARISON@27:17
interface Sink<T> {
    fun get(): T
    fun put(value: T)
}
fun <T> build(block: Sink<T>.() -> Unit): T = TODO()
fun <T> T.mark() {}
fun consume(value: Any?) {}
val <T> T.flag: Boolean get() = true
operator fun <T> T.plus(value: Int): Unit = Unit
fun fixed() {
    build {
        put("text")
        get().mark()
        println(get().toString())
        val ref: () -> Unit = get()::mark
        println(get().flag)
        get() + 1
    }
}
fun openValues() {
    build {
        consume(get())
        println("${get()}")
        println(get() === null)
        put("text")
    }
}
