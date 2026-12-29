@JvmInline
value class Id(var raw: Int) //~ K14010 later-error

fun after() {
    missing() //~ K06004
}
