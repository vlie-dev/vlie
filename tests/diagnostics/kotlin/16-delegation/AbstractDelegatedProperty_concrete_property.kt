//! tests: K16008 concrete-property
//! expect: none
object Cell {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 1
    operator fun setValue(thisRef: Any?, property: Any?, value: Int) {}
}

abstract class Holder {
    val value: Int by Cell
}
