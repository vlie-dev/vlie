data class Box(x: Int) //~ K14006 later-error

fun after() {
    missing() //~ K06004
}
