//! tests: K06015 iterator
//! verdict: kotlinc 2.4.20 reject h=260af9216d8d141d ITERATOR_AMBIGUITY@11:15
interface Left
interface Right
interface Both : Left, Right

operator fun Left.iterator(): Iterator<Int> = TODO()
operator fun Right.iterator(): Iterator<String> = TODO()

fun use(x: Both) {
    for (i in x) {
           // ^ K06015
    }
}
