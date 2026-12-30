//! verdict: kotlinc 2.5.0 accept h=fbc020f0a53e7a6e
//! tests: K12006 non-null-function-invoke
//! expect: none
fun run(g: () -> Int): Int = g()
