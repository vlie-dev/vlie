//! verdict: kotlinc 2.4.20 reject h=46e08a120bd7b9d4 NAME_IN_CONSTRAINT_IS_NOT_A_TYPE_PARAMETER@3:19 INITIALIZER_TYPE_MISMATCH@7:20
//! tests: K09010 recovery
fun <T> f() where X : Number = Unit
               // ^ K09010

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
