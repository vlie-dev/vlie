//! verdict: kotlinc 2.4.20 reject h=3bc9cee3a41dce31 UNRESOLVED_REFERENCE@4:5 VARIABLE_EXPECTED@4:15
//! tests: K04003 unknown-receiver
fun write() {
    missing().count = 1 //~ K06004
}
