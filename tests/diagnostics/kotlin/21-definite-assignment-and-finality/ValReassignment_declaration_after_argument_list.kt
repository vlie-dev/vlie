//! at: K01048@7:26 K01048@13:30 K01048@19:27
//! verdict: kotlinc 2.4.20 reject h=4aa82983c3115c88 ANONYMOUS_FUNCTION_WITH_NAME@8:5 VAL_REASSIGNMENT@10:5 SYNTAX@11:2 TOO_MANY_ARGUMENTS@13:1 ANONYMOUS_FUNCTION_WITH_NAME@13:5 ANONYMOUS_FUNCTION_WITH_NAME@14:12 VAL_REASSIGNMENT@16:5 SYNTAX@17:2 ANONYMOUS_FUNCTION_WITH_NAME@19:5 SYNTAX@20:1 SYNTAX@20:1 UNRESOLVED_REFERENCE@20:7 VAL_REASSIGNMENT@23:9 SYNTAX@28:1 UNRESOLVED_REFERENCE@28:5 SYNTAX@28:12 CANNOT_INFER_PARAMETER_TYPE@28:14 CANNOT_INFER_PARAMETER_TYPE@28:14 SYNTAX@28:19 TOO_MANY_ARGUMENTS@29:5 ANONYMOUS_FUNCTION_WITH_NAME@29:9
// A declaration in the place of an argument ends a list with no `)`, right
// after its `(` and after a `,` too, and keeps its own checks.
fun use(a: Int, b: Any = 0) = a

fun afterComma() = use(1,
fun next() {
    val a = 1
    a = 2 //~ K21002 declaration-after-argument-list
}

fun afterParenthesis() = use(
fun <K, V> generic(map: Map<K, V>) {
    val b = 1
    b = 2 //~ K21002 declaration-after-argument-list
}

fun beforeClass() = use(1,
class Next {
    fun f() {
        val c = 1
        c = 2 //~ K21002 declaration-after-argument-list
    }
}

// The name of a function is the only fault of this argument.
val closed = use(1,
    fun argument(first: Int, second: Int): Int = 1
)
