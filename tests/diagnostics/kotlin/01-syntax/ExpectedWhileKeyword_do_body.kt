//! tests: K01011 declaration-after-fault
//! verdict: kotlinc 2.4.20 reject h=ca258994337c915b EXPRESSION_EXPECTED@4:5 CANNOT_INFER_PARAMETER_TYPE@4:5 SYNTAX@4:11 INITIALIZER_TYPE_MISMATCH@8:26
fun f() {
    do { } (true)
//~^ K01011 do-body
}

fun after() { val x: Int = "" }
//~^ K08001
