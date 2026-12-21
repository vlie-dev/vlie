//! expect: none
object Cell {
    operator fun getValue(thisRef: Int, property: Int): Int = 1
    operator fun setValue(thisRef: Int, property: Int, value: Int) {}
}

fun f() {
    var x by Cell
}
