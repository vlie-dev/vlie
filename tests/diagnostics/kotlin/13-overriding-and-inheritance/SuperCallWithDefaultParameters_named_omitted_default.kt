open class Base {
    open fun f(a: Int = 1, b: Int = 2): Int = a + b
}

class Derived : Base() {
    fun g(): Int = super.f(b = 3)
//                       ^ K13012 named-omitted-default
}
