//! verdict: kotlinc 2.5.0 reject h=b3d0b13e3e28b2ff UNRESOLVED_REFERENCE@23:42
//! test-modules: :test
//! tests: K06004 unknown-kclass-member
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
// ===== file: SealedInvalid.kt =====
// MODULE: :test -> :main
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
package runners

fun invalid() = RunnerType.Hosted::class.sealedSubclases //~ K06004
