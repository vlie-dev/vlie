//! verdict: kotlinc 2.4.20 reject h=56cad4dbbc20b555 NEXT_AMBIGUITY@14:18
//! tests: K06015 next
interface Left
interface Right
interface Both : Left, Right

operator fun Left.next(): Int = 1
operator fun Right.next(): Int = 2
operator fun Both.hasNext(): Boolean = false

interface Source { operator fun iterator(): Both }

fun use(value: Source) {
    for (item in value) {} //~ K06015
}
