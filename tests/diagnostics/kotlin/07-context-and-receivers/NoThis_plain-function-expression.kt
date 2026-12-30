//! verdict: kotlinc 2.4.20 reject h=4a638ea631f0b863 NO_THIS@3:11
//! tests: K07001 plain-function-expression
fun f() = this
       // ^^^^ K07001
