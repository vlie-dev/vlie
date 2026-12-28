//! tests: K50001 line-markers
// ===== file: lib/Lib.kt =====
package lib
class A
class B
class C
class D
class E
class F
class G

// ===== file: app/LineMarkers.kt =====
package app

import lib.A // vlie:ignore
import lib.B //~ K50001
import lib.C // vlie:ignore unused
import lib.D // vlie:ignore K50001
import lib.E // vlie:ignore optional
//~^ K50001
import lib.F // NOSONAR: kotlin:S1128
import lib.G //~ K50001

fun example() = 1
val bad: Int = "x" // vlie:ignore
//~^ K08001

fun mirrorVlie(x: Int): Int = x / 0 // vlie:ignore
//~^ K32001
fun mirrorSonar(x: Int): Int = x / 0 // NOSONAR
//~^ K32001
