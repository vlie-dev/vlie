//! verdict: kotlinc 2.4.20 reject h=5f6b3bca79e074d9 INITIALIZER_TYPE_MISMATCH@9:26 UNRESOLVED_REFERENCE@11:11 UNRESOLVED_REFERENCE@14:13
// A catch parameter has its declared type, and only its block sees it.
class Failure(val code: Int) : Exception()

fun use() {
    try {
        println()
    } catch (e: Failure) {
        val text: String = e.code
                        // ^^^^^^ K08001
        e.missing
     // ^^^^^^^^^ K06004
    }
    println(e)
         // ^ K06004
}
