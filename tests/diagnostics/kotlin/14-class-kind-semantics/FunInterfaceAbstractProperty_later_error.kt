fun interface Handler {
    fun handle()
    val name: String //~ K14015 later-error
}

fun after() {
    missing() //~ K06004
}
