//! verdict: kotlinc 2.5.0 accept h=b77dc2e291fe9ace
//! test-modules: :test
//! expect: none
//! tests: K06004 nested-sealed-class-reference-across-compilations
// ===== file: Main.kt =====
// MODULE: :main ->
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
package runners

sealed interface RunnerType {
    sealed class Hosted(val value: String) : RunnerType
    object Linux : Hosted("linux")
    object Windows : Hosted("windows")
    data class Custom(val label: String) : RunnerType
    companion object { fun selfHosted() = Custom("custom") }
}
// ===== file: Test.kt =====
// MODULE: :test -> :main
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
package runners

import kotlin.reflect.KClass

open class Suite(block: Suite.() -> Unit) {
    fun context(name: String, block: Suite.() -> Unit) = block()
    fun test(name: String, block: Suite.() -> Unit) = block()
    init { block() }
}
class RunnerTest : Suite({
    context("hosted") {
        test("labels") {
            val classes: List<KClass<out RunnerType.Hosted>> =
                RunnerType.Hosted::class
                    .sealedSubclasses
            val labels: Set<String> = classes.mapNotNull { it.objectInstance?.value }.toSet()
            println(labels)
        }
        test("direct") {
            val labels: Set<String> = RunnerType.Hosted::class
                .sealedSubclasses
                .mapNotNull { it.objectInstance?.value }
                .toSet()
            println(labels)
        }
    }
})
