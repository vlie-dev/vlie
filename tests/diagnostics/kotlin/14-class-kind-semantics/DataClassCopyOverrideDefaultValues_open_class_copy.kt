open class Base {
    open fun copy(x: Int): Base = this
}
data class Derived(val x: Int) : Base()
        // ^^^^^^^ K14034 open-class-copy
