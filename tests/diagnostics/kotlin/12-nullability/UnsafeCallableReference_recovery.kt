//! verdict: kotlinc 2.4.20 reject h=778d09e5c69b88a0 UNSAFE_CALLABLE_REFERENCE@3:24 INITIALIZER_TYPE_MISMATCH@7:20
//! tests: K12011 recovery
fun f(s: String?) = s::length
                 // ^ K12011

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
