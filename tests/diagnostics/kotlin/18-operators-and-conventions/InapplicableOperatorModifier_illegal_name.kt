// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class V

operator fun V.foo(o: V): V = this //~ K18002 illegal-name
operator fun V.and(o: V): V = this //~ K18002 illegal-name
operator fun V.mod(o: V): V = this //~ K18002 mod-name
operator fun V.modAssign(o: V) {} //~ K18002 mod-name
operator fun V.componentX() = 1 //~ K18002 illegal-name
