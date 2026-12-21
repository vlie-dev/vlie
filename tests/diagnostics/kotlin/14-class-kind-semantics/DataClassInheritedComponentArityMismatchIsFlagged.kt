open class Base {
    open fun component1(x: Int): Int = x
}
data class Derived(val x: Int) : Base()
        // ^^^^^^^ K14033
