//! expect: none
//! tests: K01062 member-on-next-line
//! verdict: kotlinc 2.4.20 accept h=cd88ea18d70aafcd
fun f(a: String?) {
    a?.
        length
}
