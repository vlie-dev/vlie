//! tests: K14021 extension-member
//! expect: none
data class P(val x: Int) {
    fun String.component1(): Int = 1
    fun Int.copy(x: Int): Int = x
}
