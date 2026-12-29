open class Base {
    fun component1(): Int = 0
}

data class Derived(val x: Int) : Base() //~ K14033 final-component
