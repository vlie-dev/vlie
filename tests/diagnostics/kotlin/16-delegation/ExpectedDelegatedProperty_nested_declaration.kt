//! tests: K16009 nested-declaration
object Cell {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 1
    operator fun setValue(thisRef: Any?, property: Any?, value: Int) {}
}

expect class Outer {
    companion object {
        val value: Int by Cell //~ K16009
    }
}
