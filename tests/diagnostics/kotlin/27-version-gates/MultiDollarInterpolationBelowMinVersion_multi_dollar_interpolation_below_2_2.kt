//! tests: K27011 report-once
//! tests: K27011 multi-dollar-interpolation-below-2-2
//! tests: K27011 below-stable
//! language-version: 2.1
//! verdict: kotlinc 2.4.21 reject h=13aefa399142c7a6 UNSUPPORTED_FEATURE@7:12
val price = 5
val text = $$"cost $price and $$price" //~ K27011 multi-dollar-interpolation-below-2-2
