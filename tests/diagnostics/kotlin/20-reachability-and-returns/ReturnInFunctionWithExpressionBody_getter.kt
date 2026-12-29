// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
val size get() = if (true) return 1 else 0 //~ K20002 getter

val typed: Int get() = return 1

class Box {
    val count get() = if (true) return 1 else 0 //~ K20002 getter
}
