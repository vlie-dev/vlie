//! expect: none
//! tests: K14021 leading-zero
data class Point(val x: Int) {
    fun component01(): Int = x
    fun component0(): Int = x
}
