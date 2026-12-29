//! language-version: 2.2
//! verdict: kotlinc 2.4.20 reject h=e662c78ddf2f9f87 RETURN_IN_FUNCTION_WITH_EXPRESSION_BODY@6:17
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
var value: Int = 0
    set(next) = return //~ K20002 setter
