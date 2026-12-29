//! verdict: kotlinc 2.4.20 reject h=0fb1d5068e92c4dc CONST_VAL_NOT_TOP_LEVEL_OR_OBJECT@3:5
class Holder {
    const val X: Int = 1 //~ K02014 continues-after-wrong-scope
    val ok: Int = 2
}
