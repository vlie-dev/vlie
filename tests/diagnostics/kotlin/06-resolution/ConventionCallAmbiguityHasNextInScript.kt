// ===== file: loop.kts =====
interface HasIntHasNext {
    operator fun hasNext(): Boolean
    operator fun next(): Int
}
interface HasStringHasNext {
    operator fun hasNext(): Boolean
}
interface BothHasNext : HasIntHasNext, HasStringHasNext

interface HasUniqueIterator {
    operator fun iterator(): BothHasNext
}

fun use(x: HasUniqueIterator) {
    for (i in x) { //~ K06015 script-hasnext
    }
}
