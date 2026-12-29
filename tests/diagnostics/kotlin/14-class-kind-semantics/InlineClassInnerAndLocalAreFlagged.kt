//! verdict: kotlinc 2.4.20 reject h=dacf40e8c041cd6c WRONG_MODIFIER_CONTAINING_DECLARATION@4:9 VALUE_CLASS_NOT_TOP_LEVEL@4:15 VALUE_CLASS_NOT_TOP_LEVEL@8:11 WRONG_MODIFIER_CONTAINING_DECLARATION@13:5 VALUE_CLASS_NOT_TOP_LEVEL@13:11 VALUE_CLASS_NOT_TOP_LEVEL@18:5 WRONG_MODIFIER_TARGET@18:5
class B1 {
    companion object {
        inner inline class C11(val x: Int)
        //~^ K14023
    }

    inner inline class C21(val x: Int)
    //~^ K14023
}

object B2 {
    inner inline class C31(val x: Int)
    //~^ K14023
}

fun foo() {
    inline class C4(val x: Int)
    //~^ K14020
}
