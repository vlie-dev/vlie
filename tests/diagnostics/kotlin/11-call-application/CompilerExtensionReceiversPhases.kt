//! verdict: kotlinc 2.5.0 reject h=9e1bc0e6b35d6876 NONE_APPLICABLE@40:9 UNRESOLVED_REFERENCE@43:23
//! tests: K06004 composite-phase-smart-cast
//! tests: K11003 local-extension-phase-dispatch
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package arrowphases

class CompilerContext
class ExtensionStorage
interface Phase { object Empty : Phase }
data class Composite(val phases: List<Phase>) : Phase
class Configuration : Phase
class Analysis : Phase
class Codegen : Phase
class Plugin(val meta: CompilerContext.() -> List<Phase>)

interface Registry {
    fun ExtensionStorage.register(phase: Configuration, ctx: CompilerContext) {}
    fun ExtensionStorage.register(phase: Analysis, ctx: CompilerContext) {}
    fun ExtensionStorage.register(phase: Codegen, ctx: CompilerContext) {}
    fun ExtensionStorage.registerAll(ctx: CompilerContext, plugins: List<Plugin>) {
        plugins.forEach { plugin ->
            plugin.meta.invoke(ctx).forEach { currentPhase ->
                fun Phase.registerPhase() {
                    when (this) {
                        is Phase.Empty -> Unit
                        is Composite -> phases.map(Phase::registerPhase)
                        is Configuration -> register(this, ctx)
                        is Analysis -> register(this, ctx)
                        is Codegen -> register(this, ctx)
                        else -> Unit
                    }
                }
                currentPhase.registerPhase()
            }
        }
    }
    fun ExtensionStorage.invalid(phase: Phase, ctx: CompilerContext) {
        register(phase, ctx) //~ K11003
    }
}
fun Phase.invalid() = phases //~ K06004
