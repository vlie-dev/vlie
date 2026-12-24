//! tests: K50001 operator-convention
// ===== file: lib/Ops.kt =====
package lib

class V(val x: Int)

class Box(var v: V)

operator fun V.plus(o: V): V = V(x + o.x)

operator fun V.minus(o: V): V = V(x - o.x)

operator fun V.unaryMinus(): V = V(-x)

operator fun V.compareTo(o: V): Int = x - o.x

operator fun V.contains(i: Int): Boolean = i == x

operator fun V.get(i: Int): Int = i

operator fun V.set(i: Int, value: Int) {}

operator fun V.inc(): V = V(x + 1)

operator fun V.invoke(): Int = x

operator fun V.timesAssign(o: Int) {}

operator fun V.rangeTo(o: V): Int = o.x

operator fun V.div(o: V): V = o

// ===== file: app/Use.kt =====
package app

import lib.V
import lib.plus
import lib.minus
import lib.unaryMinus
import lib.compareTo
import lib.contains
import lib.get
import lib.set
import lib.inc
import lib.invoke
import lib.timesAssign
import lib.rangeTo
import lib.div
//~^ K50001

fun use(a: V, b: V): Int {
    var c = a + b
    c -= b
    c++
    c *= 2
    c[0] = c[1]
    val less = -a < b
    val has = 1 in a
    val span = a..b
    when (1) {
        in a -> {}
        else -> {}
    }
    return c()
}
