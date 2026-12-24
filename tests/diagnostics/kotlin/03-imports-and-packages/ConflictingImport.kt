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
//~^ K03005
