@JvmInline
value class Id(val v: Int) {
    val y by lazy { 1 } //~ K14037 later-error
}

fun after() {
    missing() //~ K06004
}
