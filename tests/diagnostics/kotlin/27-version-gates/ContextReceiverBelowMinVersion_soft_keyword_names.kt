//! tests: K27006 soft-keyword-names
//! language-version: 2.3
//! verdict: kotlinc 2.5.0 reject h=026b04e19b9624e9 UNSUPPORTED_FEATURE@4:17 UNSUPPORTED_FEATURE@5:21
val anonymous = context(value: Int, out: Int) fun(): Int = value + out //~ K27006 soft-keyword-names
val withParameter = context(open: Int) fun(x: Int): Int = x + open //~ K27006 soft-keyword-names
