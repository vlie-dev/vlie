//! verdict: kotlinc 2.4.20 reject h=4c61d8147b9a7dfe PROPERTY_INITIALIZER_IN_INTERFACE@3:18
interface Contract {
    val x: Int = 1 //~ K02027 continues-after-initializer
    fun ok(): Int = 2
}
