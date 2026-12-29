//! verdict: kotlinc 2.4.20 reject h=49f2614eff8e4096 RECURSION_IN_INLINE@5:9
//! tests: K11001 inline-method-self-recursion
class C {
    inline fun loop() {
        loop()
     // ^^^^^^ K11001
    }
}
