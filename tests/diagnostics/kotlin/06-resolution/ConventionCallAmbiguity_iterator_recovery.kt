//! verdict: kotlinc 2.4.20 reject h=0e8b04bba49e0b71 ITERATOR_AMBIGUITY@11:18
//! tests: K06015 recovery-after-iterator
interface Left
interface Right
interface Both : Left, Right

operator fun Left.iterator(): Iterator<Int> = TODO()
operator fun Right.iterator(): Iterator<String> = TODO()

fun use(value: Both) {
    for (item in value) {} //~ K06015
    for (item in listOf(1)) {}
}
