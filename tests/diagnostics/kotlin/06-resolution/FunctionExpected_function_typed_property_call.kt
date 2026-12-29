//! verdict: kotlinc 2.4.20 accept h=ae90d164177da379
//! tests: K06007 function-typed-property-call
//! expect: none
package p

class Clock {
    fun nanos(): Long = 1L
}

open class Maker(val make: () -> Clock, val scale: (Int) -> Clock)

class Sub(make: () -> Clock) : Maker(make, { make() })

interface Source<T> {
    val next: () -> T
}

class Both(val pick: () -> Clock) {
    fun pick(n: Int): String = "a"
}

object Clocks {
    val fresh: () -> Clock = { Clock() }
}

class Holder {
    companion object {
        val held: () -> Clock = { Clock() }
    }
}

fun Maker.scale(n: Int): String = "extension"

fun make(n: Int, m: Int): Int = n + m

fun own(m: Maker): Long = m.make().nanos()

fun taken(m: Maker): Long = m.scale(2).nanos()

fun inherited(s: Sub): Long = s.make().nanos()

fun safe(m: Maker?): Long? = m?.make()?.nanos()

fun generic(s: Source<Clock>): Long = s.next().nanos()

fun <T : Maker> bounded(t: T): Long = t.make().nanos()

fun beside(b: Both): Long = b.pick().nanos() + b.pick(1).length

fun single(): Long = Clocks.fresh().nanos() + Holder.held().nanos()
