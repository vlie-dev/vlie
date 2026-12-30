//! tests: K16003 when-subject
//! tests: K16004 when-subject
//! tests: K16009 executable-body
//! tests: K22005 delegated-subject
annotation class Tag
object Cell {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 1
    operator fun setValue(thisRef: Any?, property: Any?, value: Int) {}
}

interface Holder {
    fun first(): Int = when (@delegate:Tag val value = 1) { else -> value }
    fun second(): Int = when (val value: Int by Cell) { else -> 1 } //~ K22005
}

expect class Expected {
    fun use(): Int {
        val local by Cell
        return local
    }
}
