//! tests: K06004 receivers-around-local-class
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=e4c31a2b327026b6 RETURN_VALUE_NOT_USED@11:5 RETURN_VALUE_NOT_USED@22:5 RETURN_VALUE_NOT_USED@32:5 RETURN_VALUE_NOT_USED@38:13
// A class declared in a body keeps the receivers around it, and an extension
// it declares has its own receiver first.
class A {
    val a: Int = 1
    fun f() {}
}
fun literal() {
    with(A()) {
        object {
            fun read() {
                a
                f()
            }
            fun String.extension() = length + a
        }
    }
}
fun A.extension() {
    object {
        fun read(): A {
            a
            f()
            return this@extension
        }
        fun String.nested() = length + a
    }
}
fun members() {
    object {
        inner class C(val p: Int)
        fun C.function() = p
        val C.property: Int get() = p
        fun <T : CharSequence> T.generic(): Int = length
        fun String.receiver() {
            trim()
            val self: String = this
        }
    }
    class Local {
        val z = 1
        fun String.sum(): Int = length + z
        val String.size: Int get() = length + z
    }
}
