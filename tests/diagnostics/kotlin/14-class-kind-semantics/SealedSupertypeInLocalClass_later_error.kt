sealed class S

fun f() {
    class C : S() //~ K14029 later-error
}

fun after() {
    missing() //~ K06004
}
