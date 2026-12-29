annotation class Tag {
    fun helper() {} //~ K14009 later-error
}

fun after() {
    missing() //~ K06004
}
