//! tests: K12004 smart-cast-flow
class Box {
    val size: Int = 0
}

// #246: narrowing established by an early-exit guard survives into the
// continuation (the then-branch always returns).
fun earlyExitReturn(x: Box?): Int {
    if (x == null) return 0
    return x.size
}

// #246: works for `throw` as well.
fun earlyExitThrow(x: Box?): Int {
    if (x == null) throw RuntimeException()
    return x.size
}

// #246: early exit via `break` narrows the continuation inside the loop too —
// `x` is `Box` after the guard.
fun earlyExitBreak(x: Box?): Int {
    while (true) {
        if (x == null) break
        return x.size
    }
    return 0
}

// #246: early exit via `continue` narrows the rest of the loop body — `x` is
// `Box` after the guard.
fun earlyExitContinue(x: Box?): Int {
    var n = 0
    while (n < 1) {
        n = n + 1
        if (x == null) continue
        return x.size
    }
    return 0
}

// #249: `||` early-exit narrows both operands via De Morgan.
fun orEarlyExit(a: Box?, b: Box?): Int {
    if (a == null || b == null) return 0
    return a.size + b.size
}

// #247: a narrowing established before a loop survives if the loop does not
// reassign the variable.
fun loopPreservesNarrowing(x: Box?): Int {
    if (x == null) return 0
    var sum = 0
    while (sum < 10) {
        sum = sum + x.size
    }
    return sum
}

// #247: a narrowing is dropped when the loop reassigns the variable — the read
// of `y` inside the loop body is `Box?` again, not `Box`, because the back edge
// may carry the reassigned (nullable) value.
fun loopReassignsDropsNarrowing(start: Box?): Int {
    var y = start
    if (y == null) return 0
    var i = 0
    while (i < 10) {
        val cur = y
        i = i + 1
        y = start
    }
    return 0
}

fun declaredTypeAfterBranch(x: Box?) {
    if (x != null) { x.size }
    x.size //~ K12004 declared-nullable
}
