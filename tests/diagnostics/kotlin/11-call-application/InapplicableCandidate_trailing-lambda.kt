//! verdict: kotlinc 2.4.20 accept h=3507c2e5cc2d2407
//! tests: K11003 trailing-lambda
//! expect: none
class C {
    fun h(b: () -> Unit) {}
    fun f() { h { } }
}
