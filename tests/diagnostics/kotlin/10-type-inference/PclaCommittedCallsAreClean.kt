//! verdict: kotlinc 2.5.0 accept h=30bf49ffed3fb429 RETURN_VALUE_NOT_USED@16:25 RETURN_VALUE_NOT_USED_COERCION@17:21
//! expect: none
interface BodySink<T> {
    fun get(): T
    fun put(value: T)
}
class BodyBox<A, B>(val a: A, var b: B)
fun <A, B> mk(a: A): BodyBox<A, B> = TODO()
fun <T> bodyBuild(block: BodySink<T>.() -> Unit): T = TODO()
fun <T> identity(value: T): T = value
fun independent(): List<String> {
    val result = buildList {
        add("x")
        val lengths = map { it.length }
        val pair = Pair(first(), 1)
        lengths.first().inc()
        pair.second.inc()
    }
    return result
}
fun informed() {
    bodyBuild {
        put("text")
        val v = mk(get())
        v.b = 1
    }
}
fun deferred() {
    bodyBuild {
        val y = identity(get())
        val x: String = y
        put("text")
    }
}
