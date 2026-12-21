class Repo {
    fun get(): String? = null
}

fun f(r: Repo) {
    val x: String = r.get()
                 // ^^^^^^^ K12001
}
