//! expect: none
data class D(val x: Int) {
    fun copy(vararg x: Int) = this
}
