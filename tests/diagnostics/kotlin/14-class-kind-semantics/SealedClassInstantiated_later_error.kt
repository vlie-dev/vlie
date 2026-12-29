sealed class Shape

fun make() {
    Shape() //~ K14032 later-error
}

fun after() {
    missing() //~ K06004
}
