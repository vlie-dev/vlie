//! tests: K14004 with-parameters
//! expect: none
data class Point(val x: Int, val y: Int) {
    fun sum(): Int = x + y
}
