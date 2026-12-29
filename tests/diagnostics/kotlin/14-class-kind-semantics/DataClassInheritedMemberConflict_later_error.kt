open class Base {
    fun copy(x: Int): Base = this
}

data class Derived(val x: Int) : Base() //~ K14033 later-error

fun after() {
    missing() //~ K06004
}
