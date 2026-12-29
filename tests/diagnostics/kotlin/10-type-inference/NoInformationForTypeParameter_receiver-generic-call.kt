//! verdict: kotlinc 2.4.20 reject h=2d1a87adfda8c7ee CANNOT_INFER_PARAMETER_TYPE@8:15
//! tests: K10003 receiver-generic-call
class Repo {
    fun <T> load(): T = TODO()
}

fun useRepo(r: Repo) {
    val y = r.load()
         // ^^^^^^^^ K10003
}
