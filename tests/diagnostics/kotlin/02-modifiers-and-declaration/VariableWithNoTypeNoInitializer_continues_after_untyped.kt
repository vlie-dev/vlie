//! verdict: kotlinc 2.4.20 reject h=3584ddaf43ace96e VARIABLE_WITH_NO_TYPE_NO_INITIALIZER@3:9
fun f(): Int {
    val x //~ K02026 continues-after-untyped
    return 1
}
