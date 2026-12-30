// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun each(items: List<Int>) {
    items.forEach {
        it = 2 //~ K21002 implicit-it
    }
}
