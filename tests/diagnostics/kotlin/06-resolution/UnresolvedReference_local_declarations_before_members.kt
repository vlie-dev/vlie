//! tests: K06004 local-declarations-before-members
//! verdict: kotlinc 2.4.20 reject h=6c9055bf2d711d17 INITIALIZER_TYPE_MISMATCH@13:20 INITIALIZER_TYPE_MISMATCH@21:24
// A local declaration of a body around a use comes before the members of an
// implicit receiver and of a class declared in that body.
interface Named { var name: Int }
class R {
    val foo: Int = 1
    fun bar(): Int = 1
}
fun variables(foo: String, bar: () -> String) {
    with(R()) {
        val s: String = foo
        val n: Int = foo //~ K08001
        val called: String = bar()
    }
    object {
        val foo: Int = 1
        fun bar(): Int = 1
        fun read() {
            val s: String = foo
            val n: Int = foo //~ K08001
            val called: String = bar()
            val own: Int = this.foo + this.bar()
        }
    }
    class Local {
        val foo: Int = foo.length
        inner class Inner {
            fun read(): Int = foo.length
        }
    }
}
fun functions() {
    fun bar(): String = ""
    with(R()) {
        val s: String = bar()
    }
    object {
        fun bar(): Int = 1
        fun read() {
            val s: String = bar()
        }
    }
}
// A value the call can't invoke gives way to the function.
fun notCallable(bar: Int) {
    object {
        fun bar(): Int = 1
        fun read(): Int {
            val n: Int = bar()
            return n
        }
    }
}
fun assigned(name: String) {
    object : Named {
        override var name: Int = 1
        fun write() {
            this.name = 2
        }
    }
}
