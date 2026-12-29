//! verdict: kotlinc 2.4.20 accept h=9588aa493ffb1a82
//! tests: K06008 overload-unique
//! expect: none
fun p(x: Int) {}
fun p(x: String) {}

fun call() {
    p(5)
}
