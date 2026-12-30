//! verdict: kotlinc 2.5.0 reject h=81571fcda855caa6 NO_VALUE_FOR_PARAMETER@24:5 SYNTAX@42:18 ARGUMENT_TYPE_MISMATCH@42:23 SYNTAX@42:30 SYNTAX@43:22 SYNTAX@43:28 SYNTAX@43:31
//! at: K01010@42:30 K01010@43:28 K01020@43:31
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

@Target(AnnotationTarget.TYPE)
annotation class Ui(val label: String = "")
fun row(title: String, description: @Ui (() -> Unit)? = null, trailing: @Ui ((String) -> Unit)? = null,
        explicit: @Ui("x") (() -> Unit)? = null) {
    description?.invoke()
    trailing?.invoke(title)
    explicit?.invoke()
}
fun projection(values: List<@Ui (() -> Unit)?>, body: (@Ui (() -> Unit)?) -> Unit) {
    values.forEach { body(it) }
}
fun main() {
    row("title")
    row("title", trailing = { println(it.length) })
    row("title", description = {})
    projection(listOf(null, {})) { it?.invoke() }
}
fun invalid() {
    row() //~ K11002
}
fun nonNullable(callback: @Ui (() -> Unit) = {},
                parameterized: @Ui ((Int) -> Unit),
                projected: List<@Ui (() -> Unit)> = emptyList()) {
    callback()
    parameterized(1)
    projected.forEach { it() }
}
fun sibling(named: @Ui (value: String) -> Unit,
            spacedArguments: @Ui ("label") (() -> Unit),
            commented: @Ui /* type */ (() -> Unit),
            receiver: @Ui (() -> Unit).() -> Unit) {
    named("value")
    spacedArguments()
    commented()
    receiver({})
}
val invalidType: @Ui (String)? = null
typealias Adjacent = @Ui() -> Unit
