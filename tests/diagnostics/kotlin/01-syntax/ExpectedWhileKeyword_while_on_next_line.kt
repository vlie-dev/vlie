//! expect: none
//! tests: K01011 while-on-next-line
//! verdict: kotlinc 2.4.20 accept h=ff362f0e983dca3a
fun f(c: Boolean) {
    do { }
    while (c)
}
