class Repo {
    fun <T> load(): T = TODO()
}

fun useRepo(r: Repo) {
    val y = r.load()
         // ^^^^^^^^ K10003
}
