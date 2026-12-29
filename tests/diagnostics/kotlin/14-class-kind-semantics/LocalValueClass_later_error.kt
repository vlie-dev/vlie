fun f() {
    @JvmInline
    value class L(val v: Int) //~ K14020 later-error
}

fun after() {
    missing() //~ K06004
}
