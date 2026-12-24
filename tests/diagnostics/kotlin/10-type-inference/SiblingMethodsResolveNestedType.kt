//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class SiblingMethodsResolveNestedType {
    class Value(val number: Int)

    fun make(): Value = Value(1)
    fun first(): Int = make().number
    fun second(): Int = Value(2).number
}
