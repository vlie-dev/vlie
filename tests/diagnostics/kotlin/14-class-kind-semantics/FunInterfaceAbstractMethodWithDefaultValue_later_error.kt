fun interface Runner {
    fun run(times: Int = 1) //~ K14017 later-error
}

fun after() {
    missing() //~ K06004
}
