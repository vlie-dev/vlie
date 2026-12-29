// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
val count: Int = 0
    get() {
        field = 1 //~ K21002 backing-field-in-getter
        return field
    }
