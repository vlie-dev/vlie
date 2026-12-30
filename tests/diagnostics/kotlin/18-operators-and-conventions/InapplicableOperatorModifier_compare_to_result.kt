// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class C {
    operator fun compareTo(o: C): Unit {} //~ K18002 compare-to-result
}
