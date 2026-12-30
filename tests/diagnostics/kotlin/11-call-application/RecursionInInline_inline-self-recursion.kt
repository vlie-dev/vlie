//! verdict: kotlinc 2.4.20 reject h=c356f167939145a4 RECURSION_IN_INLINE@4:5
//! tests: K11001 inline-self-recursion
inline fun f() {
    f()
 // ^^^ K11001
}
