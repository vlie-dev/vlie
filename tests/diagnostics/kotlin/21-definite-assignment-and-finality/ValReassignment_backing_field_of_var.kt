//! tests: K21002 backing-field-of-var
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
var count: Int = 0
    get() {
        field += 1
        return field
    }
    set(value) {
        field = value
    }
