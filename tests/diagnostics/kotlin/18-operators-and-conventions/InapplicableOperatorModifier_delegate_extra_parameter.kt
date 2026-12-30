//! language-version: 2.4
//! verdict: kotlinc 2.5.0 reject h=86a64451135923f6 INAPPLICABLE_OPERATOR_MODIFIER@10:1 INAPPLICABLE_OPERATOR_MODIFIER@11:1
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import kotlin.reflect.KProperty

class V

operator fun V.getValue(a: Any?, p: KProperty<*>, extra: Int) = 1 //~ K18002 delegate-extra-parameter
operator fun V.setValue(a: Any?, p: KProperty<*>, v: Int, extra: Int) {} //~ K18002 delegate-extra-parameter
