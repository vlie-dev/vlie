// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class V {
    operator fun equals(o: V): Boolean = true //~ K18002 equals-not-overriding
}
class W {
    operator fun equals(other: Any): Boolean = true //~ K18002 equals-not-overriding
}

operator fun V.equals(o: Any?): Boolean = true //~ K18002 equals-extension
