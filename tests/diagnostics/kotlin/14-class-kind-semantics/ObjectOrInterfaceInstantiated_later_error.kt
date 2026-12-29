interface Bar

fun make() {
    Bar() //~ K14035 later-error
}

fun after() {
    missing() //~ K06004
}
