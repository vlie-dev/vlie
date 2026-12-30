//! verdict: kotlinc 2.4.20 reject h=90cb7295ad945576 UPPER_BOUND_VIOLATED@5:32 INITIALIZER_TYPE_MISMATCH@9:20
//! tests: K09013 recovery
package p

fun f(k: kotlin.reflect.KClass<String?>) {}
                            // ^^^^^^^ K09013

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
