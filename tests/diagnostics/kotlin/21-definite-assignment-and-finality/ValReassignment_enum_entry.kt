// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
enum class Color { RED, GREEN }

fun repaint() {
    Color.RED = Color.GREEN //~ K21002 enum-entry
}
