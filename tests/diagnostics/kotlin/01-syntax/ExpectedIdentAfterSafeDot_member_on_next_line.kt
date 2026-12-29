//! expect: none
//! tests: K01062 member-on-next-line
fun f(a: String?) {
    a?.
        length
}
