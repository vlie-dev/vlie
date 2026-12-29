class Outer {
    @JvmInline
    inner value class Id(val v: Int) //~ K14023 later-error
}

fun after() {
    missing() //~ K06004
}
