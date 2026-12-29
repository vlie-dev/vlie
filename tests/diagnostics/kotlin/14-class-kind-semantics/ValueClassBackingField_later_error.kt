@JvmInline
value class Id(val v: Int) {
    val y: Int = 0 //~ K14024 later-error
}

fun after() {
    missing() //~ K06004
}
