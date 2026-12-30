//! verdict: kotlinc 2.5.0 reject h=bab497f5f00da21a UNRESOLVED_REFERENCE@8:41 UNSAFE_CALL@9:42 INAPPLICABLE_CANDIDATE@13:35
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Scope {
    private val String.marker: Int get() = length
}
fun invalidPrivate(text: String) = text.marker //~ K06004
fun invalidNullable(text: String?) = text.length //~ K12004
class A(val name: String)
class B(val name: String)
fun propertyFor(ref: kotlin.reflect.KProperty1<A, String>): String = ref.get(A(""))
fun invalidRef() = propertyFor(B::name) //~ K11003
