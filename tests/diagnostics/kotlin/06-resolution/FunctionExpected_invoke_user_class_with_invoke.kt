//! verdict: kotlinc 2.4.20 accept h=f5bc5db0602873e2
//! tests: K06007 invoke-user-class-with-invoke
//! expect: none
class Callable {
    operator fun invoke() {}
}

fun f(c: Callable) {
    c()
}
