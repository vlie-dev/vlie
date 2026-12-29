//! expect: none
//! tests: K16007 member-get-value
object Cell {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 1
}

class Holder {
    val x by Cell
}
