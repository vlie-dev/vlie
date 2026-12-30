//! verdict: kotlinc 2.4.20 reject h=2e0e2067e6640f29 UNRESOLVED_REFERENCE@3:15
//! tests: K09016 unknown-name
fun <T> f() { missing //~ K06004
}
