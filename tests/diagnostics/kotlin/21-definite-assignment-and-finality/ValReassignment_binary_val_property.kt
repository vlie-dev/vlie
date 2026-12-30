// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun write(text: String, items: List<Int>) {
    text.length = 1 //~ K21002 binary-val-property
    items.size = 0 //~ K21002 binary-val-property
}
