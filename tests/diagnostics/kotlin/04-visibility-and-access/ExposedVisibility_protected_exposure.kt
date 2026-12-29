//! tests: K04001 protected-exposure
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=e49a593a5158883b
internal class Module

abstract class Holder<T>

open class Base {
    protected class Nested
    protected open fun take(n: Nested) {}
    protected open val kept: Nested? = null
}

class Derived : Base() {
    protected fun own(n: Nested) {}
    override fun take(n: Nested) {}
    override val kept: Nested? = null
    protected inner class Held : Holder<Nested>()
}

open class Keeper {
    internal open fun module(): Module = Module()
}

class Sub : Keeper() {
    override fun module(): Module = Module()
}

sealed class Closed(module: Module)
class Locked private constructor(module: Module)
