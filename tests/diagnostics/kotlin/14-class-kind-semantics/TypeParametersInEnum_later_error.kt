enum class Mode<T> { ON } //~ K14008 later-error

fun after() {
    missing() //~ K06004
}
