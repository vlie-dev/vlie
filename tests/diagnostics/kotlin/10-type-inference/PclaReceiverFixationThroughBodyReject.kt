//! tests: K11003 pcla-operator-receiver-fixed
//! verdict: kotlinc 2.5.0 reject h=e0fa63ad96008759 ARGUMENT_TYPE_MISMATCH@15:13 ARGUMENT_TYPE_MISMATCH@20:13 ARGUMENT_TYPE_MISMATCH@25:13 ARGUMENT_TYPE_MISMATCH@31:13
interface Slot<T> { fun get(): T; fun put(value: T) }
fun <T> build(block: Slot<T>.() -> Unit): T = TODO()
class Indexed {
    operator fun get(index: Int): Int = 0
    operator fun set(index: Int, value: Int) {}
    operator fun invoke(value: Int): Int = value
    operator fun plusAssign(value: Int) {}
}
fun operatorForms() {
    build {
        put(Indexed())
        get()[0] = 1
        put("text") //~ K11003
    }
    build {
        put(Indexed())
        get()[0]
        put("text") //~ K11003
    }
    build {
        put(Indexed())
        get()(0)
        put("text") //~ K11003
    }
    build {
        put(Indexed())
        val value = get()
        value += 1
        put("text") //~ K11003
    }
}
