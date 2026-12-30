//! verdict: kotlinc 2.5.0 reject h=5072378d71679e49 IMPLICIT_NOTHING_RETURN_TYPE@3:5
//! tests: K10002 binary-nothing-return
fun f() = error("error") //~ K10002
