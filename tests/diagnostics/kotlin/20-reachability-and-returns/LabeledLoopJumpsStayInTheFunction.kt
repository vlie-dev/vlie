//! tests: K20001 labeled-loop-jump
//! expect: none
// `break@label` and `continue@label` jump to the labeled loop, never out of
// the function, so the `return` after the loop is reachable and returns on
// every path.
class Item(val weight: Int)

fun heaviest(items: List<Item>): Item? {
    var best: Item? = null
    outer@ for (item in items) {
        for (other in items) {
            if (other.weight > item.weight) {
                continue@outer
            }
        }
        best = item
    }
    return best
}

fun firstOver(limit: Int): Int {
    var i = 0
    outer@ while (true) {
        while (true) {
            i++
            if (i > limit) break@outer
        }
    }
    return i
}

fun countDown(start: Int): Int {
    var left = start
    rounds@ do {
        left--
        if (left == 3) continue@rounds
    } while (left > 0)
    return left
}
