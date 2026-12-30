//! verdict: kotlinc 2.5.0 accept h=1431c1316f885370
//! tests: K08001 primitive-result-compatible
//! expect: none
fun f() {
    val x: Int = 1 + 2
    val b: Boolean = true && false
}
