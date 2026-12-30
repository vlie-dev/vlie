//! verdict: kotlinc 2.5.0 reject h=7c354d996acc477b EXPRESSION_EXPECTED_PACKAGE_FOUND@8:19
// ===== file: p/nested/Alias.kt =====
package p.nested

typealias Text = String
// ===== file: main.kt =====
fun read() {
    val found = p.nested //~ K06010 alias-only-package
}
