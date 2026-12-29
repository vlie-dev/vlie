data class P(val x: Int) {
    fun component1(): Int = x //~ K14021 later-error
}

fun after() {
    missing() //~ K06004
}
