//! tests: K16010 bodiless-setter
//! expect: none
object Cell {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 1
    operator fun setValue(thisRef: Any?, property: Any?, value: Int) {}
}

class Holder {
    var value: Int by Cell
        private set
}
