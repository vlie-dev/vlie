//! tests: K11003 pcla-labeled-outer-receiver
//! verdict: kotlinc 2.5.0 reject h=986d7e211efaca81 ARGUMENT_TYPE_MISMATCH@18:25
//! types: recorded
interface NestedSlot<T> {
    fun put(value: T)
    fun get(): T
}
fun <T> outer(block: NestedSlot<T>.() -> Unit): T = TODO()
fun <T> inner(block: NestedSlot<T>.() -> Unit): T = TODO()
fun requiresInt(value: Int) {}
fun requiresText(value: String) {}

fun wrongOuter() {
    val result = outer {
        put("text")
        inner {
            put(1)
            requiresInt(this@outer.get()) //~ K11003
        }
        Unit
    }
    println(result.length)
}

fun compatibleOuter() {
    val result = outer {
        put("text")
        inner {
            put(1)
            requiresText(this@outer.get())
            requiresInt(get())
        }
        Unit
    }
    println(result.length)
}
