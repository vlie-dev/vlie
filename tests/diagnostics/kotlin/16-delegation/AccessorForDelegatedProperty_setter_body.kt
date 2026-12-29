//! tests: K16010 setter-body
object Cell {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 1
    operator fun setValue(thisRef: Any?, property: Any?, value: Int) {}
}

class Holder {
    var value: Int by Cell //~ K16010
        set(next) {}
}
