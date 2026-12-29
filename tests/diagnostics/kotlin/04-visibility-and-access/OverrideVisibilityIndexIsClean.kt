//! expect: none
open class Base {
    protected class Hidden
    protected open fun first(x: Hidden): Hidden = x
    protected open fun second(x: Hidden): Hidden = x
}
class Child : Base() {
    override fun first(x: Hidden): Hidden = x
    override fun second(x: Hidden): Hidden = x
}
class Other : Base() {
    override fun second(x: Hidden): Hidden = x
    override fun first(x: Hidden): Hidden = x
}
