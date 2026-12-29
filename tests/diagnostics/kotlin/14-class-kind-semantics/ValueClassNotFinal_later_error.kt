@JvmInline
open value class Id(val v: Int) //~ K14022 later-error

fun after() {
    missing() //~ K06004
}
