//! verdict: kotlinc 2.5.0 reject h=48733b7e3bff3020 CANNOT_INFER_PARAMETER_TYPE@22:19 CANNOT_INFER_PARAMETER_TYPE@22:19
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Wrapped<V>
class Pairing<K, V>

fun <K, V> produce(): Pairing<K, Wrapped<V>> = Pairing<K, Wrapped<V>>()
fun <K, V> use(value: Pairing<K, Wrapped<V>>) {}
fun <T> choose(vararg values: T): T = values[0]

fun <K, V> test(known: Pairing<K, Wrapped<V>>, condition: Boolean) {
    val branch = if (condition) known else produce()
    use(branch)
    val matched = when { condition -> known; else -> produce() }
    use(matched)
    val selected = choose(known, produce())
    use(selected)
}

fun missing() {
    choose(Any(), produce()) //~ K10003 joint-compound-vararg-evidence
    //~^ K10003 joint-compound-vararg-evidence
}
