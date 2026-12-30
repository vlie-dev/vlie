//! verdict: kotlinc 2.4.20 reject h=5d1878ba7f36345f EXPANSIVE_INHERITANCE@5:15 INITIALIZER_TYPE_MISMATCH@9:20
//! tests: K09017 recovery
interface Base<T>

class Wrapper<T> : Base<Wrapper<Wrapper<T>>>
   // ^^^^^^^ K09017

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
