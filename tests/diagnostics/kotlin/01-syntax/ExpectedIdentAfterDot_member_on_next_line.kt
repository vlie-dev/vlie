//! expect: none
//! tests: K01061 member-on-next-line
//! verdict: kotlinc 2.4.20 accept h=6637c21b6dc01eee
fun f(a: String) {
    a.
        length
}
