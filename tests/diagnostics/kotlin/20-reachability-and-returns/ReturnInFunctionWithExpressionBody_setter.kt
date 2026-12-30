//! language-version: 2.2
//! verdict: kotlinc 2.5.0 reject h=faa320e409e6eb41 RETURN_IN_FUNCTION_WITH_EXPRESSION_BODY@6:17
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
var value: Int = 0
    set(next) = return //~ K20002 setter
