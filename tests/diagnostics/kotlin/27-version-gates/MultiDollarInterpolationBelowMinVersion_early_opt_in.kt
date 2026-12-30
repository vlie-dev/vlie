//! tests: K27011 early-opt-in
//! language-version: 2.1
//! options: -Xmulti-dollar-interpolation
//! expect: none
//! verdict: kotlinc 2.4.21 accept h=be643ae342539346
val price = 5
val text = $$"cost $price and $$price"
