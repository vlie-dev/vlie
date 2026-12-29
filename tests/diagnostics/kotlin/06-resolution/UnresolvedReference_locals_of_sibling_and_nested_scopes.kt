//! verdict: kotlinc 2.4.20 accept h=d285d878e6ca809a
//! tests: K06004 locals-of-sibling-and-nested-scopes
//! expect: none
// Each use binds the declaration whose scope holds it: the branches of an
// `if` and two loops declare one name at different types, a lambda's local
// shares a name with a later local, nested blocks and a lambda read locals
// of a long declaration chain, and the nested blocks of an extension
// function read its receiver's members beside their own locals.
class Box(val size: Int) {
    fun doubled(): Int = size * 2
}

fun g(a: Int, block: () -> Int): Int = block() + a

fun Box.total(c: Boolean): Int {
    var sum = size
    if (c) {
        val twice = size * 2
        if (twice > 0) {
            val more = twice + doubled()
            sum += more + size
        }
    }
    return sum
}

fun f(c: Boolean): Int {
    var total = 0
    if (c) {
        val x = "text"
        total += x.length
    } else {
        val x = 2
        total += x + 1
    }
    var n = 0
    while (n < 2) {
        val step = 1
        n += step
    }
    while (n < 4) {
        val step = 2L
        n += step.toInt()
    }
    val block = {
        val y = "lambda"
        y.length
    }
    val y = 4
    val v0 = y
    val v1 = v0 + 1
    val v2 = v1 + 1
    val v3 = v2 + 1
    val v4 = v3 + 1
    val v5 = v4 + 1
    val v6 = v5 + 1
    val v7 = v6 + 1
    if (c) {
        val deep = v0
        if (deep > 0) {
            val deeper = deep + v7
            total += deeper + y
        }
    }
    total += g(v1) {
        val twice = v7 * 2
        g(twice) { twice + y + Box(v2).total(c) }
    }
    return total + block() + (if (c) y else v0)
}
