//! verdict: kotlinc 2.4.20 reject h=b4e7528aab86ddb2 CONFLICTING_IMPORT@10:10 CONFLICTING_IMPORT@11:10
//! tests: K50001 conflicting-import
// ===== file: a.kt =====
package a
class C
// ===== file: b.kt =====
package b
class C
// ===== file: main.kt =====
import a.C
import b.C
//~^ K03005 two-source-types
