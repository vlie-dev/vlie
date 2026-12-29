//! expect: none
//! verdict: kotlinc 2.4.20 accept h=636c9a5ae43ae29c UNCHECKED_CAST@8:23 UNCHECKED_CAST@9:26 UNCHECKED_CAST@10:82 UNCHECKED_CAST@11:29
// The `}` after a type closes the block around it, and a `->` inside a type
// makes no lambda of the block.
annotation class Mark

fun casts(flag: Boolean, value: Any) {
    if (flag) { value as () -> Unit }
    while (flag) { value as (Int) -> Int }
    if (flag) { val same: (Int) -> Int = { it }; println(same(1)) } else { value as () -> Unit }
    if (flag) @Mark { value as () -> Unit }
}

// A lambda inside the brackets or the braces of a delegate belongs to the
// delegate. The first brace outside them opens the class body.
interface Shape

fun make(shape: () -> Shape): Shape = shape()

class ByWhen(kind: Int) : Shape by when (kind) {
    1 -> make { object : Shape {} }
    else -> make { object : Shape {} }
}

class ByIf(flag: Boolean) : Shape by if (flag) { make { object : Shape {} } } else { make { object : Shape {} } }

class ByObject : Shape by object : Shape { fun local() { run { } } }

class ByNested(shape: Shape) : Shape by object : Shape by shape { fun local() { run { } } } { fun member() {} }

class ByTry : Shape by try { make { object : Shape {} } } finally { run { } }

class ByCall : Shape by make({ make { object : Shape {} } })

fun useAll(shape: Shape) {
    ByNested(shape).member()
}
