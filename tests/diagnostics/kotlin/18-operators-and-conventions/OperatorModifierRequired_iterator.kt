// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Steps {
    fun hasNext() = false
    fun next() = 1
}
class Bag { fun iterator() = Steps() }
class Sequence2 { operator fun iterator() = Steps() }
class Pair2 { fun component1() = 1 }
class Action { fun invoke() = 0 }

fun use(bag: Bag, seq: Sequence2, pair: Pair2, action: Action) {
    for (x in bag) {} //~ K18005 iterator
    for (x in seq) {} //~ K18005 has-next-and-next
    //~^ K18005 has-next-and-next
    val (one) = pair //~ K18005 component
    action() //~ K18005 invoke
}
