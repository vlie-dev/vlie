open class Base {
    open fun copy(x: Int): Base = this
}

data class Derived(val x: Int) : Base() //~ K14034 later-error

fun after() {
    missing() //~ K06004
}
