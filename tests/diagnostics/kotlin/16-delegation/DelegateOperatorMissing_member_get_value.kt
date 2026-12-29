//! expect: none
//! tests: K16006 member-get-value
object Cell {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 1
}

fun f() {
    val x by Cell
}
