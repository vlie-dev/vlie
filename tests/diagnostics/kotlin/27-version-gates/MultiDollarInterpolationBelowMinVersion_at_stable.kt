//! tests: K27011 at-stable
//! language-version: 2.2
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=43bbbf1603adcbc8
val price = 5
val text = $$"cost $price and $$price"
