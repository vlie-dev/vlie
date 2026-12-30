//! verdict: kotlinc 2.4.20 reject h=6d0129eb1fcaa560 NULL_FOR_NONNULL_TYPE@3:40
//! tests: K12002 binary-type
fun f() { val result: java.util.Date = null //~ K12002
}
