//! verdict: kotlinc 2.4.20 reject h=3040b21fa4648cbc UPPER_BOUND_VIOLATED@5:23 INITIALIZER_TYPE_MISMATCH@9:20
//! tests: K09006 recovery
class Pair<A, B : Number>(val first: A, val second: B)

fun f(): Pair<String, String>? = null
                   // ^^^^^^ K09006

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
