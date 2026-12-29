//! expect: none
//! tests: K16007 read-write
object Cell {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 1
    operator fun setValue(thisRef: Any?, property: Any?, value: Int) {}
}

class Holder {
    var x by Cell
}
