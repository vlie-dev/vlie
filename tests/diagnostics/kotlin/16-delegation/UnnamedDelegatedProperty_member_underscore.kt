//! tests: K16013 member-underscore
//! expect: none
object Cell {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 1
}

class Holder {
    val _ by Cell
}
