//! verdict: kotlinc 2.4.20 reject h=5d0885f6900c072d UNRESOLVED_REFERENCE@3:32
//! tests: K12001 unknown-result
fun f() { val result: String = missing() //~ K06004
}
