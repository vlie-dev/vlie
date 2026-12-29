//! verdict: kotlinc 2.4.20 reject h=7296f6ac150c2315 HAS_NEXT_MISSING@13:18 NEXT_MISSING@13:18
//! tests: K06004 for-loop-iterator-without-steps
// The iterator a `for` loop asks `source` for has neither `hasNext()` nor
// `next()`. kotlinc reports each missing step at the loop's range, and so
// does each of the loop's two synthetic calls.
class Cursor

class Source {
    operator fun iterator(): Cursor = Cursor()
}

fun drain(source: Source) {
    for (item in source) {
//               ^^^^^^ K06004
//               ^^^^^^ K06004
    }
}
