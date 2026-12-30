//! verdict: kotlinc 2.4.20 reject h=d95bc35bd1c57af1 UNRESOLVED_REFERENCE@4:34
//! tests: K09008 unknown-bound
open class Known
fun <T> f() where T : Known, T : Missing = Unit //~ K06001
