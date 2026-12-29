interface Base {
    fun copy(x: Int): Base = this
}
data class Derived(val x: Int) : Base
        // ^^^^^^^ K14034 interface-copy
