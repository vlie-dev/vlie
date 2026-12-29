//! verdict: kotlinc 2.4.20 reject h=b763673141e53430 ABSTRACT_FUNCTION_IN_NON_ABSTRACT_CLASS@3:5
class Concrete {
    abstract fun f() //~ K02022 continues-after-abstract
    fun ok(): Int = 1
}
