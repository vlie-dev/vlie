//! verdict: kotlinc 2.5.0 reject h=f703a383185914f9 PACKAGE_CANNOT_BE_IMPORTED@7:10
// ===== file: p/nested/Alias.kt =====
package p.nested

typealias Text = String
// ===== file: main.kt =====
import p.nested //~ K03002 alias-only-package
