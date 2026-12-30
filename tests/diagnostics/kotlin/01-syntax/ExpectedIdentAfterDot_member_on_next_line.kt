//! expect: none
//! tests: K01061 member-on-next-line
//! verdict: kotlinc 2.5.0 accept h=6637c21b6dc01eee RETURN_VALUE_NOT_USED@6:9
fun f(a: String) {
    a.
        length
}
