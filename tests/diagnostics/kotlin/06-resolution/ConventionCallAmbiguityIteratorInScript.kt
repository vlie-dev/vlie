// ===== file: loop.kts =====
interface HasIntIterator {
    operator fun iterator(): Iterator<Int>
}
interface HasStringIterator {
    operator fun iterator(): Iterator<String>
}
interface BothIterators : HasIntIterator, HasStringIterator

fun use(x: BothIterators) {
    for (i in x) { //~ K06015 script-iterator
    }
}
