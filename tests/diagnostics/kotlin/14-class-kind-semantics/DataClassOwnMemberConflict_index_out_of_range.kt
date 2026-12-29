//! expect: none
//! tests: K14021 index-out-of-range
data class Point(val x: Int, val y: Int) {
    fun component99(): Int = 99
    fun copy2(): Point = this
}
