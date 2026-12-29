// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun f() {
    throw java.lang.StringBuilder() //~ K23001 jdk-class
}
