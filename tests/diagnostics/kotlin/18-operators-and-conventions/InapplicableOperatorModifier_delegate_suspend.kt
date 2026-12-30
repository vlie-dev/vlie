// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import kotlin.reflect.KProperty
import kotlin.reflect.KProperty0

class V

operator fun V.getValue(a: Any?) = 1 //~ K18002 delegate-parameter-count
operator fun V.setValue(a: Any?, p: KProperty<*>) {} //~ K18002 delegate-parameter-count
operator fun V.provideDelegate(a: Any?) = 1 //~ K18002 delegate-parameter-count
operator fun V.getValue(a: Int, p: Int) = 1 //~ K18002 delegate-property-type
operator fun V.getValue(a: Long, p: KProperty0<*>) = 1 //~ K18002 delegate-property-type
operator fun V.setValue(a: Any?, p: KProperty<Int>, v: Int) {} //~ K18002 delegate-property-type
suspend operator fun V.getValue(a: String, p: KProperty<*>) = 1 //~ K18002 delegate-suspend
