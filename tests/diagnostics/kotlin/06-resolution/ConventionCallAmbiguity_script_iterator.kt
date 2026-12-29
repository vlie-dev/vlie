//! verdict: kotlinc 2.4.20 reject h=a7c53f6abef70662 ITERATOR_AMBIGUITY@11:15
// ===== file: loop.kts =====
interface Left
interface Right
interface Both : Left, Right

operator fun Left.iterator(): Iterator<Int> = TODO()
operator fun Right.iterator(): Iterator<String> = TODO()

fun use(x: Both) {
    for (i in x) { //~ K06015 script-iterator
    }
}
