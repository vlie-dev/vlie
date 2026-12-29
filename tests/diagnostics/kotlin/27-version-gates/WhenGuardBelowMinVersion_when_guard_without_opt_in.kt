//! tests: K27005 report-once
//! tests: K27005 when-guard-without-opt-in
//! tests: K27005 below-stable
//! language-version: 2.1
//! verdict: kotlinc 2.4.20 reject h=1492fb43f1e12627 UNSUPPORTED_FEATURE@7:15
fun guarded(x: Any) = when (x) {
    is String if x.length > 0 -> 1 //~ K27005 when-guard-without-opt-in
    else -> 0
}
