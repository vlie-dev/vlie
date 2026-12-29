//! verdict: kotlinc 2.4.20 reject h=fe33aece834cc046 UNSAFE_OPERATOR_CALL@3:35 INITIALIZER_TYPE_MISMATCH@7:20
//! tests: K12005 recovery
fun add(a: Int?, b: Int): Int = a + b
                             // ^ K12005

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
