//! tests: K01018 declaration-after-fault
//! verdict: kotlinc 2.4.20 reject h=ce81878e81ac1ed2 INITIALIZER_REQUIRED_FOR_DESTRUCTURING_DECLARATION@4:5 UNSUPPORTED_FEATURE@4:6 UNRESOLVED_REFERENCE@4:14 UNSUPPORTED_FEATURE@4:21 UNRESOLVED_REFERENCE@4:29 SYNTAX@4:37 INITIALIZER_TYPE_MISMATCH@9:26
fun f(p: Pair<Int, Int>) {
    (val a = first, val b = second) p
//~^ K02025
//~^^ K01018 full-form-destructuring
}

fun after() { val x: Int = "" }
//~^ K08001
