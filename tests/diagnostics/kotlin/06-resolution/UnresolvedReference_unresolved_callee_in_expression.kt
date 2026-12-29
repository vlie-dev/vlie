//! verdict: kotlinc 2.4.20 reject h=250d2f3255f092d0 UNRESOLVED_REFERENCE@3:22
//! tests: K06004 unresolved-callee-in-expression
fun compute(): Int = missingHelper()
                  // ^^^^^^^^^^^^^^^ K06004
