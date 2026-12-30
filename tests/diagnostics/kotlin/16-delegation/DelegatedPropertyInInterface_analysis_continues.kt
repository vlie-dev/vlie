//! tests: K16003 analysis-continues
//! tests: K16004 analysis-continues
//! tests: K16008 analysis-continues
//! tests: K16009 analysis-continues
//! tests: K16010 analysis-continues
//! tests: K16011 analysis-continues
//! tests: K16012 analysis-continues
//! tests: K16013 analysis-continues
//! options: -Xreturn-value-checker=check
object Cell {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 1
    operator fun setValue(thisRef: Any?, property: Any?, value: Int) {}
}

annotation class Tag

interface Contract {
    val inInterface: Int by Cell //~ K16003
}

abstract class Holder {
    abstract val abstracted: Int by Cell
// The delegate-specific diagnostic owns this condition.
//~^^ K16008
    val accessed: Int by Cell //~ K16010
        get() = 1
    @delegate:Volatile var volatile: Int by Cell //~ K16012
    @delegate:Tag val plain: Int = 1 //~ K16004
}

expect val expected: Int by Cell //~ K16009

const val constant: Int by Cell
// The delegate-specific diagnostic owns this condition.
//~^^ K16011

fun locals() {
    val _ by Cell //~ K16013
}

fun after() = missing() //~ K06004
