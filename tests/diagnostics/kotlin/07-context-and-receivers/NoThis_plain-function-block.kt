//! verdict: kotlinc 2.5.0 reject h=c873385ed2facb9e NO_THIS@4:13
//! tests: K07001 plain-function-block
fun g() {
    val y = this
         // ^^^^ K07001
}
