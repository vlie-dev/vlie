//! verdict: kotlinc 2.4.20 reject h=a9a9691482e9facd UNRESOLVED_REFERENCE@6:22
//! tests: K15001 unresolved-call
@RequiresOptIn
annotation class Unstable

fun compute(): Int = missingHelper()
                  // ^^^^^^^^^^^^^^^ K06004
