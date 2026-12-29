interface Marker

annotation class Tag : Marker //~ K14012 later-error

fun after() {
    missing() //~ K06004
}
