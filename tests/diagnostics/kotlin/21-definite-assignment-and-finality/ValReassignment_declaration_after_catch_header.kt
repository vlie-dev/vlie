//! at: K01001@6:26 K01001@15:26 K01001@26:26
//! verdict: kotlinc 2.4.20 reject h=108391651f527556 SYNTAX@7:5 SYNTAX@7:8 UNRESOLVED_REFERENCE@7:9 CANNOT_INFER_PARAMETER_TYPE@7:13 SYNTAX@7:14 VAL_REASSIGNMENT@9:9 SYNTAX@16:5 SYNTAX@16:10 UNRESOLVED_REFERENCE@16:11 VAL_REASSIGNMENT@19:13 SYNTAX@27:5 SYNTAX@27:8 UNRESOLVED_REFERENCE@27:9 SYNTAX@27:14 SYNTAX@27:16 UNRESOLVED_REFERENCE@28:13
// A declaration on its own line ends the header of a `catch` with no `)`.
fun beforeFunction() {
    try {
    } catch (e: Exception
    fun next() {
        val a = 1
        a = 2 //~ K21002 declaration-after-catch-header
    }
}

fun beforeClass() {
    try {
    } catch (e: Exception
    class Next {
        fun f() {
            val b = 1
            b = 2 //~ K21002 declaration-after-catch-header
        }
    }
}

fun beforeProperty() {
    try {
    } catch (e: Exception
    val next = 1
    println(next)
}
