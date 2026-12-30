//! verdict: kotlinc 2.4.20 reject h=6946755e43b3f0cf BOUNDS_NOT_ALLOWED_IF_BOUNDED_BY_TYPE_PARAMETER@5:30 INITIALIZER_TYPE_MISMATCH@9:20
//! tests: K09011 recovery
open class A

fun <T, U : T> f() where U : A = Unit
     // ^ K09011

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
