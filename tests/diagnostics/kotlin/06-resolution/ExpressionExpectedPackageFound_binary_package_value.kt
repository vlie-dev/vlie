//! verdict: kotlinc 2.4.20 reject h=413a7b75ffdd0ae5 EXPRESSION_EXPECTED_PACKAGE_FOUND@5:22
//! tests: K06010 binary-package-value
//! tests: K06010 recovery-after-package
fun broken() {
    val value = java.time //~ K06010
    val valid = java.time.Instant.EPOCH
}
