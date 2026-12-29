//! verdict: kotlinc 2.4.20 reject h=0db77db5d0445ab6 UNRESOLVED_REFERENCE@5:12
//! tests: K06017 unknown-context-type
context(logger: String)
fun log() {}
context(a: Missing, b: Int) //~ K06001
fun use() { log() }
