//! tests: K14021 generic-member
//! expect: none
data class P(val x: Int) {
    fun <T> copy(x: Int): P = this
    fun <T> component1(): Int = 1
}
