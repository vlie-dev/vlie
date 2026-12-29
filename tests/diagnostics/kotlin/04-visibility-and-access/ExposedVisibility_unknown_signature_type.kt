//! verdict: kotlinc 2.4.20 reject h=8320dba82b042d7f UNRESOLVED_REFERENCE@4:19
//! tests: K04001 unknown-signature-type
//! tests: K04004 unknown-type
fun expose(value: Missing): Int = 1 //~ K06001
