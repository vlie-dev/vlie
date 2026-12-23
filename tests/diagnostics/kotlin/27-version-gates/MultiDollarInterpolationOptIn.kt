//! language-version: 2.1
//! options: -Xmulti-dollar-interpolation
//! expect: none
val price = 5
val text = $$"cost $price and $$price"
