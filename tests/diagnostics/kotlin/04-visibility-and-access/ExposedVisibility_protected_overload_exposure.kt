//! tests: K04001 protected-overload-exposure
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=1ab3f8140317f908
open class Base {
    protected class Nested

    open fun take(n: Int): String = ""
    protected open fun take(n: String): Nested = Nested()
    protected open fun put(vararg n: Int): Nested = Nested()
    open fun put(vararg n: String): String = ""
}

class Derived : Base() {
    override fun take(n: String): Nested = Nested()
    override fun put(vararg n: Int): Nested = Nested()
}

open class Box<T> {
    protected class Held

    protected open fun keep(t: T): Held = Held()
    open fun keep(t: Int, u: Int): String = ""
}

class Words : Box<String>() {
    override fun keep(t: String): Held = Held()
}
