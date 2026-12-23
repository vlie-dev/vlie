//! language-version: 2.1
val price = 5
val text = $$"cost $price and $$price" //~ K27011 multi-dollar-interpolation-below-2-2
