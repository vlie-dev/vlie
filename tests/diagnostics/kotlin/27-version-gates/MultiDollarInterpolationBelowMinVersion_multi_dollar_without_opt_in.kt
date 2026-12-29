//! tests: K27011 multi-dollar-without-opt-in
//! language-version: 2.1
//! verdict: kotlinc 2.4.20 reject h=badb417aac5ad402 UNSUPPORTED_FEATURE@4:34
fun price(amount: Int): String = $$"$$$amount" //~ K27011 multi-dollar-without-opt-in
