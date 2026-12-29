//! tests: K16003 local-property
//! expect: none
object Cell {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 1
    operator fun setValue(thisRef: Any?, property: Any?, value: Int) {}
}

interface Holder {
    fun use() {
        val value: Int by Cell
    }
}
