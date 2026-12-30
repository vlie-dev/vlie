//! tests: K27011 multi-dollar-without-opt-in
//! language-version: 2.1
//! verdict: kotlinc 2.4.21 reject h=e19459f05d3d9f65 UNSUPPORTED_FEATURE@4:34
fun price(amount: Int): String = $$"$$$amount" //~ K27011 multi-dollar-without-opt-in
