//! expect: none
//! tests: K01007 parenthesized-conditions
fun f(c: Boolean, a: List<Int>) {
    if (c) { }
    while (c) { }
    for (x in a) { }
}
