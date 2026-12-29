open enum class Mode { ON } //~ K14003 later-error

fun after() {
    missing() //~ K06004
}
