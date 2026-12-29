//! tests: K27011 report-once
//! tests: K27011 multi-dollar-interpolation-below-2-2
//! tests: K27011 below-stable
//! language-version: 2.1
//! verdict: kotlinc 2.4.20 reject h=d7f3dab6f29ac50b UNSUPPORTED_FEATURE@7:12
val price = 5
val text = $$"cost $price and $$price" //~ K27011 multi-dollar-interpolation-below-2-2
