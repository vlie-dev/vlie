enum class E(val a: Int) {
    X //~ K14027 later-error
}

fun after() {
    missing() //~ K06004
}
