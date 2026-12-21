//! expect: none
object Cell {
    operator fun getValue(thisRef: Int, property: Int): Int = 1
}

fun f() {
    val x by Cell
}
