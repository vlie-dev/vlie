//! verdict: kotlinc 2.5.0 reject h=2212e208e5bb84c3 UNSAFE_IMPLICIT_INVOKE_CALL@3:33
//! tests: K12006 unsafe-implicit-invoke-on-nullable
fun run(g: (() -> Int)?): Int = g()
                             // ^^^ K12006
