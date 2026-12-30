//! verdict: kotlinc 2.4.20 reject h=6654a13a30afbfff CONFLICTING_PROJECTION@5:19 INITIALIZER_TYPE_MISMATCH@9:20
//! tests: K09007 recovery
class Consumer<in T>

fun f(): Consumer<out String>? = null
               // ^^^^^^^^^^ K09007

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
