//! expect: none
//! tests: K14021 other-parameters
data class Point(val x: Int, val y: Int) {
    fun copy(): Point = Point(x, y)
    fun component1(extra: Int): Int = x + extra
}
