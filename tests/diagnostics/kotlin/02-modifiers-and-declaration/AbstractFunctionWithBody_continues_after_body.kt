//! verdict: kotlinc 2.4.20 reject h=7fe97c7ec8aebe48 ABSTRACT_FUNCTION_WITH_BODY@3:5
abstract class Base {
    abstract fun block() {} //~ K02020 continues-after-body
    fun ok(): Int = 1
}
