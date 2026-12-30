//! language-version: 2.1
//! kotlin-compiler: 2.1.10
//! tests: K13012 own-default
//! verdict: kotlinc 2.1.10 reject h=cd50c84619c2f9b3 SUPER_CALL_WITH_DEFAULT_PARAMETERS@32:48
// This compiler reports the defaults that the called function declares, and
// not those it inherits.
interface Contract {
    fun value(x: Int = 1): String
}

interface Default : Contract {
    override fun value(x: Int): String = "default"
}

abstract class Base : Contract

class Inherited : Base(), Default {
    override fun value(x: Int): String = super.value()
}

class Qualified : Base(), Default {
    override fun value(x: Int): String = super<Default>.value()
}

open class Own {
    open fun value(x: Int = 1): String = ""
}

abstract class Between : Own()

class Declared : Between() {
    override fun value(x: Int): String = super.value() //~ K13012 own-default
}
