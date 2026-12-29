//! verdict: kotlinc 2.4.20 reject h=1381e7b9dd005866 PACKAGE_CANNOT_BE_IMPORTED@6:10
// ===== file: lib.kt =====
package a.b
class C
// ===== file: main.kt =====
import a.b
//~^ K03002 source-package
