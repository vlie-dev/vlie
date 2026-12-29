//! tests: K06015 convention-call-inherited-twice
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=b57a40cefdc1211e
interface HasIterator {
    operator fun iterator(): Iterator<Int>
}
interface HasIteratorToo {
    operator fun iterator(): Iterator<Int>
}
interface Both : HasIterator, HasIteratorToo

operator fun Collection<Int>.component1(): Int = 1
operator fun List<Int>.component1(): Int = 2

fun use(x: Both, xs: List<Int>) {
    for (i in x) {
    }
    val (first) = xs
}
