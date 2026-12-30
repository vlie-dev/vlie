//! verdict: kotlinc 2.4.20 reject h=f20d60a62fb54519 INITIALIZER_TYPE_MISMATCH@3:16 UNRESOLVED_REFERENCE@5:14
//! tests: K08001 independent-stages
val count: Int = "text"
//~^ K08001
val result = missing
//~^ K06004
