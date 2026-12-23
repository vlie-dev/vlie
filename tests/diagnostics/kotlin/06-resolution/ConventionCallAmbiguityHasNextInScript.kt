// ===== file: loop.kts =====
interface Left
interface Right
interface Both : Left, Right

operator fun Left.hasNext(): Boolean = false
operator fun Right.hasNext(): Boolean = false

interface Source {
    operator fun iterator(): Both
}
operator fun Both.next(): Int = 1

fun use(x: Source) {
    for (i in x) { //~ K06015 script-hasnext
    }
}
