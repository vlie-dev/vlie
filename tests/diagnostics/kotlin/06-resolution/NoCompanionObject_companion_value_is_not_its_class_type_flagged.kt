//! verdict: kotlinc 2.4.20 reject h=d6760c4d71bdfdef INITIALIZER_TYPE_MISMATCH@8:19 INITIALIZER_TYPE_MISMATCH@10:19
//! tests: K06009 companion-value-is-not-its-class-type-flagged
class Holder {
    companion object
}

fun f() {
    val s: String = String
                 // ^^^^^^ K08001
    val h: Holder = Holder
                 // ^^^^^^ K08001
}
