abstract class Shape

fun make() {
    Shape() //~ K14031 later-error
}

fun after() {
    missing() //~ K06004
}
