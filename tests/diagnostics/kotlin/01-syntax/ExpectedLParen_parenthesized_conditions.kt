//! expect: none
//! tests: K01007 parenthesized-conditions
//! verdict: kotlinc 2.4.20 accept h=6587a5d4a46ec2a5
fun f(c: Boolean, a: List<Int>) {
    if (c) { }
    while (c) { }
    for (x in a) { }
}
