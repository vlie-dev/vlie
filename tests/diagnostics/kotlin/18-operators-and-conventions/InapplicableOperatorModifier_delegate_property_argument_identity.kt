//! tests: K18002 delegate-property-type
//! varies: a nested class shadows Any and a typealias denotes kotlin.Any?
//! verdict: kotlinc 2.5.0 reject h=79f0a8fd7a450d65 INAPPLICABLE_OPERATOR_MODIFIER@12:5
// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
import kotlin.reflect.KProperty

typealias NullableAny = kotlin.Any?

class Value {
    class Any
    operator fun getValue(owner: kotlin.Any?, property: KProperty<Any?>): Int = 1 //~ K18002 delegate-property-type
    operator fun provideDelegate(owner: kotlin.Any?, property: KProperty<NullableAny>): Int = 1
}
