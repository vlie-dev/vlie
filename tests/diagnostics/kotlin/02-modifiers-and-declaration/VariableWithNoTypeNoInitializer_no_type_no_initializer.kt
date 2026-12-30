//! verdict: kotlinc 2.5.0 reject h=0b9d4a7ddb4d4c0c VARIABLE_WITH_NO_TYPE_NO_INITIALIZER@3:9
fun f() {
    val x //~ K02026 no-type-no-initializer
}
