// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class V

operator fun V.timesAssign(o: V) = 1 //~ K18002 inferred-result
operator fun V.compareTo(o: V) = "" //~ K18002 inferred-result
operator fun V.contains(o: V) = o //~ K18002 inferred-result
operator fun V.inc() = 1 //~ K18002 inferred-result
