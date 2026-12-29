//! expect: none
//! tests: K16006 read-write
object Cell {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 1
    operator fun setValue(thisRef: Any?, property: Any?, value: Int) {}
}

fun f() {
    var x by Cell
}
