//! expect: none
class Cell {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 1
}

class Holder {
    val value: Int by Cell()
}
