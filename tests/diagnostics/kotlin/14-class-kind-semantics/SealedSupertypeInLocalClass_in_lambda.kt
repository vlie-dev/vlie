sealed interface S

fun f() {
    run {
        class C : S //~ K14029 in-lambda
    }
}
