//! verdict: kotlinc 2.4.20 reject h=20154001a36bdd5a EXPRESSION_EXPECTED_PACKAGE_FOUND@8:22
//! tests: K06010 package-as-return-value
// ===== file: lib.kt =====
package org.acme

class Widget
// ===== file: main.kt =====
fun get(): Any = org.acme
              // ^^^^^^^^ K06010
