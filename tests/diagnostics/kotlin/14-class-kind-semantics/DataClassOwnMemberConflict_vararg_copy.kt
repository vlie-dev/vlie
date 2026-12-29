//! expect: none
//! tests: K14021 vararg-copy
data class D(val x: Int) {
    fun copy(vararg x: Int) = this
}
