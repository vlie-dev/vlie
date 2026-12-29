//! verdict: kotlinc 2.4.20 reject h=13ebfc661922bdbc UNRESOLVED_REFERENCE@42:15 UNRESOLVED_REFERENCE@43:25 UNRESOLVED_REFERENCE@44:22
//! tests: K10006 lambda-operands-take-the-operators-parameter-types
class Box {
    fun size() = 1
}

fun interface Sizer {
    fun of(box: Box): Int
}

class Pick {
    operator fun get(by: (Box) -> Int) = 1
    operator fun plus(by: (Box) -> Int) = 2
    operator fun minusAssign(by: (Box) -> Int) {}
}

class Event {
    operator fun plusAssign(sizer: Sizer) {}
}

operator fun Pick.times(by: Box.(Int) -> Int) = 3

fun named(pick: Pick, event: Event, handlers: MutableList<(Box) -> Unit>) {
    pick[{ box -> box.size() }]
    pick + { box -> box.size() }
    pick * { n -> size() + n }
    pick -= { box -> box.size() }
    event += { box -> box.size() }
    handlers += { box -> box.size() }
}

fun implicit(pick: Pick, event: Event, handlers: MutableList<(Box) -> Unit>) {
    pick[{ it.size() }]
    pick + { it.size() }
    pick * { size() + it }
    pick -= { it.size() }
    event += { it.size() }
    handlers += { it.size() }
}

fun flagged(pick: Pick, handlers: MutableList<(Box) -> Unit>) {
    pick[{ it.missing() }] //~ K06004
    pick + { box -> box.missing() } //~ K06004
    handlers += { it.missing() } //~ K06004
}
