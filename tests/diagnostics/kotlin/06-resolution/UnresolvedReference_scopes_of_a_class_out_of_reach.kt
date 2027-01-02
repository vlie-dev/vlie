//! tests: K06004 scopes-of-a-class-out-of-reach
//! tests: K07004 scopes-of-a-class-out-of-reach
//! verdict: kotlinc 2.5.0 reject h=64359d8fb238260c UNRESOLVED_REFERENCE@15:13 UNRESOLVED_REFERENCE@16:15 INVISIBLE_REFERENCE@28:13 INVISIBLE_REFERENCE@29:13 UNRESOLVED_REFERENCE@33:20 UNRESOLVED_REFERENCE@34:19 INACCESSIBLE_OUTER_CLASS_RECEIVER@41:17 INACCESSIBLE_OUTER_CLASS_RECEIVER@42:19
// A class has no scope of an interface, of a private member of a superclass
// or of an enum class it extends by a function.
package reach

interface Limited {
    companion object {
        val limit = 1
        fun bound() {}
    }
}
class Both : Limited {
    val a = limit //~ K06004
    fun b() = bound() //~ K06004
}

open class Base {
    companion object {
        val limit = 1
        private val token = 1
    }
    private val secret = 1
}
class Derived : Base() {
    val a = limit
    val b = token //~ K04002
    val c = secret //~ K04002
}

enum class Color
fun Color.list() = values() //~ K06004
fun Color.all() = entries //~ K06004
fun Color.qualified() = Color.values()

class Outer {
    val size = 1
    fun make() {}
    class Nested {
        val a = size //~ K07004
        fun b() = make() //~ K07004
    }
    inner class Inner {
        val a = size
        fun b() = make()
    }
}
