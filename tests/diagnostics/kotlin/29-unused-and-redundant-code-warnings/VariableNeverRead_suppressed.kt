//! tests: K29002 suppressed
//! tests: K29003 suppressed
//! tests: K29004 suppressed
//! options: -Wextra
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=c8dc7536b098b666
@Suppress("VARIABLE_NEVER_READ", "ASSIGNED_VALUE_IS_NEVER_READ")
fun unread() { var x = 1; x = 2 }
@Suppress("VARIABLE_INITIALIZER_IS_REDUNDANT")
fun overwritten(): Int { var x = 1; x = 2; return x }
