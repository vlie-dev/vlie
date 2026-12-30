//! verdict: kotlinc 2.4.20 reject h=1023b2a39ec4d919 CONST_VAL_NOT_TOP_LEVEL_OR_OBJECT@3:5 WRONG_MODIFIER_TARGET@6:5
class Holder {
    const val X: Int = 1 //~ K02014 const-in-class
}
fun f() {
    const val Y: Int = 2 //~ K02014 const-in-class
}
