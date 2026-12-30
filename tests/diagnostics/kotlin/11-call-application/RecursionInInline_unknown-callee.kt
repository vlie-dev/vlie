//! verdict: kotlinc 2.4.20 reject h=86328d020e364d7e UNRESOLVED_REFERENCE@3:18
//! tests: K11001 unknown-callee
inline fun f() { missing() //~ K06004
}
