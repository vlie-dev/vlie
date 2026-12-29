fun interface Transform {
    fun <T> apply(x: T): T //~ K14016 later-error
}

fun after() {
    missing() //~ K06004
}
