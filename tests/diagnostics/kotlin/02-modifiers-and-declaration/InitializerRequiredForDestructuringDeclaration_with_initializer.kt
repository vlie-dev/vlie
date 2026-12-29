//! verdict: kotlinc 2.4.20 accept h=78d65e779268b434
//! tests: K02025 with-initializer
//! expect: none
fun f(): Int {
    val (a, b) = 1 to 2
    return a + b
}
