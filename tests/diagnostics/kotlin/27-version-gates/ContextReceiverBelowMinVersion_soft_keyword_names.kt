//! tests: K27006 soft-keyword-names
//! language-version: 2.3
//! verdict: kotlinc 2.4.20 reject h=835516a9d6bfc808 UNSUPPORTED_FEATURE@4:17 UNSUPPORTED_FEATURE@5:21
val anonymous = context(value: Int, out: Int) fun(): Int = value + out //~ K27006 soft-keyword-names
val withParameter = context(open: Int) fun(x: Int): Int = x + open //~ K27006 soft-keyword-names
