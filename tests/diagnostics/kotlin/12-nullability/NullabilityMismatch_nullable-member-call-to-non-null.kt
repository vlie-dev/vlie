//! verdict: kotlinc 2.4.20 reject h=0ffe4760779eda80 INITIALIZER_TYPE_MISMATCH@8:19
//! tests: K12001 nullable-member-call-to-non-null
class Repo {
    fun get(): String? = null
}

fun f(r: Repo) {
    val x: String = r.get()
                 // ^^^^^^^ K12001
}
