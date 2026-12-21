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
