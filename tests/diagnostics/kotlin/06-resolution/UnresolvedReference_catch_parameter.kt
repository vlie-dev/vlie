//! verdict: kotlinc 2.4.20 reject h=5a59d4f35c741b18 INITIALIZER_TYPE_MISMATCH@10:26 UNRESOLVED_REFERENCE@12:11 UNRESOLVED_REFERENCE@15:13
//! tests: K06004 catch-parameter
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
