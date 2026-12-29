//! tests: K11002 default-call-with-unknown-initializer
//! verdict: kotlinc 2.4.20 reject h=9c07944a2443d401 UNRESOLVED_IMPORT@6:8 UNRESOLVED_REFERENCE@8:5 UNRESOLVED_REFERENCE@8:33 CANNOT_INFER_PARAMETER_TYPE@8:54 UNRESOLVED_REFERENCE@11:19 UNRESOLVED_REFERENCE@12:37
//! at: K06001@8:5 K06001@8:33 K06001@11:19
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
import unavailable.MissingNode //~ K03001

val MissingNode.parts: Sequence<MissingNode> get() = emptySequence()
fun consume(value: Int, message: String, callback: () -> Unit = {}) {}

fun process(node: MissingNode) {
    val offset = node.parts.first().position.plus(1)
    consume(offset, "sample")
}
