open class Base {
    open fun copy(): Base = this
}
data class Derived(val x: Int) : Base()
        // ^^^^^^^ K14033
