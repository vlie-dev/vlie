//! tests: K16012 user-annotation
//! expect: none
annotation class Volatile

object Cell {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 1
    operator fun setValue(thisRef: Any?, property: Any?, value: Int) {}
}

class Holder {
    @Volatile var value: Int by Cell
}
