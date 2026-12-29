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
