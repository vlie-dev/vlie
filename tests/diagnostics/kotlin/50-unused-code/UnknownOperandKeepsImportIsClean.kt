//! tests: K50001 undecided-construct
// ===== file: lib/Ops.kt =====
package lib

class V

operator fun V.plus(o: V): V = o

// ===== file: app/Use.kt =====
package app

import lib.plus

fun use() = missing() + 1
//~^ K06004
