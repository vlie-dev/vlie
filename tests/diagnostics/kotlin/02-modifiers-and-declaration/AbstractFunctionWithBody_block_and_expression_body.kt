//! verdict: kotlinc 2.4.20 reject h=fc0729ad38e473ff ABSTRACT_FUNCTION_WITH_BODY@3:5 ABSTRACT_FUNCTION_WITH_BODY@4:5
abstract class Base {
    abstract fun block() {} //~ K02020 block-and-expression-body
    abstract fun expr(): Int = 1 //~ K02020 block-and-expression-body
}
