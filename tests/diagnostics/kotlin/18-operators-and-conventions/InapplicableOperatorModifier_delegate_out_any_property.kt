//! tests: K18002 delegate-property-type
//! options: -Xreport-all-warnings
//! at: K09018@10:60 K09018@11:60 K09018@15:60 K09018@16:60
//! verdict: kotlinc 2.5.0 reject h=68d0fffa7d221206 REDUNDANT_PROJECTION@10:60 REDUNDANT_PROJECTION@11:60 INAPPLICABLE_OPERATOR_MODIFIER@15:5 REDUNDANT_PROJECTION@15:60 INAPPLICABLE_OPERATOR_MODIFIER@16:5 REDUNDANT_PROJECTION@16:60
// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
import kotlin.reflect.KProperty

class Value {
    operator fun getValue(owner: Any?, property: KProperty<out Any?>): Int = 1
    operator fun setValue(owner: Any?, property: KProperty<out Any?>, value: Int) {}
}

class Narrow {
    operator fun getValue(owner: Any?, property: KProperty<out Any>): Int = 1 //~ K18002 delegate-property-type
    operator fun setValue(owner: Any?, property: KProperty<out Int?>, value: Int) {} //~ K18002 delegate-property-type
}
