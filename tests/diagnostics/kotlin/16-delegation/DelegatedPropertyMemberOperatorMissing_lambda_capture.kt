//! expect: none
//! tests: K16007 lambda-capture
class IntLazyBox(private val initializer: () -> Int) {
    private var value: Int? = null
    operator fun getValue(thisRef: Any?, property: Any?): Int {
        val current = value
        if (current != null) return current
        val computed = initializer()
        value = computed
        return computed
    }
}

class Foo(val x: Int) {
    private val lazyVal: Int by IntLazyBox { x + 1 }

    fun use(): Int = lazyVal
}
