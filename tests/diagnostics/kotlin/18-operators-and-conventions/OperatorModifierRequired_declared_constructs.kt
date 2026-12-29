//! tests: K18005 declared-constructs
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// A delegate, a `for` loop, a destructuring declaration and a call of a
// value each take a member or an extension operator.
class Delegate {
    operator fun provideDelegate(owner: Any?, property: Any?) = this
    operator fun getValue(owner: Any?, property: Any?) = 1
    operator fun setValue(owner: Any?, property: Any?, value: Int) {}
}
class Steps {
    operator fun hasNext() = false
    operator fun next() = 1
}
class Bag
class Pair2
class Action
operator fun Bag.iterator() = Steps()
operator fun Pair2.component1() = 1
operator fun Pair2.component2() = 2
operator fun Action.invoke() = 0

var stored by Delegate()

fun use(bag: Bag, pair: Pair2, pairs: Array<Pair2>, action: Action): Int {
    var local by Delegate()
    local = 2
    val (first, second) = pair
    for (element in bag) {
    }
    for ((left, right) in pairs) {
    }
    return local + first + second + action()
}
