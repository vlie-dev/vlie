//! tests: K16009 expect-object-member
object Cell {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 1
    operator fun setValue(thisRef: Any?, property: Any?, value: Int) {}
}

expect object Holder {
    val value: Int by Cell //~ K16009
}
