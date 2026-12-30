//! tests: K18002 delegate-extra-parameter-before-2-4
//! language-version: 2.3
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=1288deeffdbccc8b INAPPLICABLE_OPERATOR_MODIFIER_WARNING@12:1 INAPPLICABLE_OPERATOR_MODIFIER_WARNING@13:1
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import kotlin.reflect.KProperty

class V

operator fun V.getValue(a: Any?, p: KProperty<*>, extra: Int) = 1
operator fun V.setValue(a: Any?, p: KProperty<*>, v: Int, extra: Int) {}
