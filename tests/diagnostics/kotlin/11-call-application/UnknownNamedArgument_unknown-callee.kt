//! verdict: kotlinc 2.4.20 reject h=ac7f34312b4f708b UNRESOLVED_REFERENCE@10:5 UNRESOLVED_REFERENCE@11:5 UNRESOLVED_REFERENCE@12:5 UNRESOLVED_REFERENCE@13:5 SPREAD_OF_NULLABLE@13:13 UNRESOLVED_REFERENCE@14:5
//! tests: K11004 unknown-callee
//! tests: K11005 unknown-callee
//! tests: K11006 unknown-callee
//! tests: K11007 unknown-callee
//! tests: K11008 unknown-callee
//! tests: K11009 unknown-callee
//! tests: K11011 unknown-callee
fun f(arr: Array<String>?) {
    missing(x = 1) //~ K06004
    missing(x = 1, x = 2) //~ K06004
    missing(x = 1, 2) //~ K06004
    missing(*arr) //~ K06004
    missing { } //~ K06004
}
