//! language-version: 2.1
//! kotlin-compiler: 2.2.0
//! tests: K21001 called
//! verdict: kotlinc 2.2.0 reject h=ca79300f083a723f UNINITIALIZED_VARIABLE@7:12
fun called(): Int {
    val block: () -> Int
    return block() //~ K21001 called
}
