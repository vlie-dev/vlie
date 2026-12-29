//! verdict: kotlinc 2.4.20 accept h=9a2962ce685b34bd
//! tests: K10003 sibling-methods-resolve-nested-type
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class SiblingMethodsResolveNestedType {
    class Value(val number: Int)

    fun make(): Value = Value(1)
    fun first(): Int = make().number
    fun second(): Int = Value(2).number
}
