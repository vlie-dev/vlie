//! verdict: kotlinc 2.4.20 accept h=de7b64e552d41083
//! tests: K11001 non-inline-recursion
//! expect: none
fun f() {
    f()
}
