//! verdict: kotlinc 2.5.0 reject h=0decede62c1a7a30 CANNOT_INFER_PARAMETER_TYPE@13:9 ARGUMENT_TYPE_MISMATCH@20:13 ARGUMENT_TYPE_MISMATCH@28:13 UNRESOLVED_REFERENCE@35:25
interface BodySink<T> {
    fun get(): T
    fun put(value: T)
}
class BodyBox<A, B>(val a: A, var b: B)
fun <A, B> mk(a: A): BodyBox<A, B> = TODO()
fun <T> bodyBuild(block: BodySink<T>.() -> Unit): T = TODO()
fun <T> identity(value: T): T = value
fun missing() {
    bodyBuild {
        put("text")
        mk(get()) //~ K10003
    }
}
fun mismatch() {
    bodyBuild {
        val y = identity(get())
        val x: Int = y //~ K08001
        put("text")
    }
}
fun nullableMismatch() {
    bodyBuild {
        val y = identity(get())
        var x = "text"
        x = y //~ K12001
        put(null as String?)
    }
}
fun wrongMemberOfIndependentCall() {
    buildList {
        add("x")
        val lengths = map { it.length }
        lengths.first().substring(0) //~ K06004
    }
}
