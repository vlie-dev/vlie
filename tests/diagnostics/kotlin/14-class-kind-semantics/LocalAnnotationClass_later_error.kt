fun f() {
    annotation class L //~ K14019 later-error
}

fun after() {
    missing() //~ K06004
}
