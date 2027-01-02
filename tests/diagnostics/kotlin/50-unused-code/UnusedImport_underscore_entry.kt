//! tests: K50001 delegate-and-construct
//! varies: an entry named `_` calls no component
//! verdict: kotlinc 2.5.0 accept h=a2de2f953855f4a8
// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: lib/Lib.kt =====
package lib

class Triple

operator fun Triple.component1(): Int = 1

operator fun Triple.component2(): Int = 2

operator fun Triple.component3(): Int = 3

// ===== file: app/Use.kt =====
package app

import lib.Triple
import lib.component1
import lib.component2
//~^ K50001
import lib.component3

fun local(triple: Triple): Int {
    val (first, _, third) = triple
    return first + third
}

fun parameter(triples: List<Triple>): List<Int> = triples.map { (first, _) -> first }
