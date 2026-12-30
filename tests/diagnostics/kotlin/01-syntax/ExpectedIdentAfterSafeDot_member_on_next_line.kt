//! expect: none
//! tests: K01062 member-on-next-line
//! verdict: kotlinc 2.5.0 accept h=cd88ea18d70aafcd RETURN_VALUE_NOT_USED@6:9
fun f(a: String?) {
    a?.
        length
}
