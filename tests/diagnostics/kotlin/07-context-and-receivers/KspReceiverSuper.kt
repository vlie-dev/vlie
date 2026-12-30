//! verdict: kotlinc 2.5.0 reject h=c28795a8c7a3f6bb AMBIGUOUS_SUPER@31:40
//! language-version: 2.4
//! api-version: 2.4
//! tests: K07003 concrete-superclass-over-abstract-interface
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

interface Declaration {
    val modifiers: Set<String>
    val origin: String
    val annotations: Sequence<String>
    val docString: String?
}
interface FunctionDeclaration : Declaration
abstract class AbstractDeclaration : Declaration {
    override val modifiers: Set<String> by lazy { setOf("base") }
    override val origin: String by lazy { "source" }
    override val annotations: Sequence<String> get() = emptySequence()
    override val docString: String? get() = null
}
abstract class FunctionDeclarationImpl : FunctionDeclaration, AbstractDeclaration() {
    override val modifiers: Set<String> get() = super.modifiers + "final"
    override val origin: String by lazy { super.origin }
    override val annotations: Sequence<String> get() = super.annotations
    override val docString: String? by lazy { super.docString }
    fun modifiersOnly(): Set<String> = super.modifiers
}
interface Left { val label: String get() = "left" }
interface Right { val label: String get() = "right" }
class Ambiguous : Left, Right {
    override val label: String get() = super.label //~ K07003
}
