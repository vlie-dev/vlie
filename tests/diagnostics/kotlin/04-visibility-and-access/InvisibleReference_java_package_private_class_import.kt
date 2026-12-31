//! verdict: kotlinc 2.5.0 reject h=9c851bac7bdd133a INVISIBLE_REFERENCE@10:10
// ===== file: p/PkgPrivate.java =====
package p;

class PkgPrivate {}

// ===== file: q/Use.kt =====
package q

import p.PkgPrivate
//~^ K04002
