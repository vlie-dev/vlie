//! verdict: kotlinc 2.5.0 reject h=b9043423e245418b SMARTCAST_IMPOSSIBLE@23:41 UNSAFE_CALL@32:14 SMARTCAST_IMPOSSIBLE@39:16 UNRESOLVED_REFERENCE@54:79
//! language-version: 2.4
//! api-version: 2.4
//! tests: K17004 open-property-indexof-declared-type
//! tests: K12004 nullable-local-when-toString
//! tests: K17004 nullable-open-property-toString
//! tests: K06004 local-overloaded-extension-smart-cast-receiver
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

interface Node { val parent: Node? }
interface Arg : Node
interface Reference : Node { val typeArguments: List<Arg> }
interface BackingField : Node { val property: Node }
fun index(candidate: Node): Int? {
    if (candidate.parent is Arg) {
        val reference = candidate.parent!!.parent as? Reference ?: return null
        return reference.typeArguments.indexOf(candidate.parent)
    }
    return null
}
fun invalidIndex(candidate: Node): Arg? {
    if (candidate.parent is Arg) return candidate.parent //~ K17004
    return null
}
fun Node.parentPretty(): String = when (val p = parent) {
    is BackingField -> p.property.toString() + ".field"
    else -> p.toString()
}
fun Node.invalidParent() = when (val p = parent) {
    is BackingField -> p.property
    else -> p.parent //~ K12004
}
interface Declaration : Node { val containingFile: Node? }
fun accepts(declaration: Declaration): Boolean =
    declaration.containingFile == null || declaration.containingFile.toString().endsWith(".class")
fun invalidFile(declaration: Declaration): Node? {
    if (declaration.containingFile != null) {
        return declaration.containingFile.parent //~ K17004
    }
    return null
}
class Session
class KaType
interface KSType
class KSTypeImpl(val type: KaType) : KSType
fun <R> analyze(block: Session.() -> R): R = Session().block()
fun toSignature(symbol: KSType): String {
    fun KaType.toSignature(): String = analyze { "value" }
    fun KSType.toSignature(): String = if (this is KSTypeImpl) analyze { type.toSignature() } else "<error>"
    return symbol.toSignature()
}
fun invalidSignature(symbol: KSType): String {
    fun KSType.toSignature(): String = if (this is KSTypeImpl) analyze { type.missingSignature() } else "<error>" //~ K06004
    return symbol.toSignature()
}
