//! tests: K27011 early-opt-in
//! language-version: 2.1
//! options: -Xmulti-dollar-interpolation
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=efb50e4e685dca61
val price = 5
val text = $$"cost $price and $$price"
