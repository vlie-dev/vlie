//! tests: K27011 at-stable
//! language-version: 2.2
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=6ac2071b219c89d0
val price = 5
val text = $$"cost $price and $$price"
