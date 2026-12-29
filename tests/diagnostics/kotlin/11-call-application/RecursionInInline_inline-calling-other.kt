//! verdict: kotlinc 2.4.20 accept h=d4e41aa16111c6fe NOTHING_TO_INLINE@6:1
//! tests: K11001 inline-calling-other
//! expect: none
fun helper() {}

inline fun f() {
    helper()
}
