// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import java.math.BigInteger

operator fun Number.dec(): String = "" //~ K18002 jdk-receiver
operator fun BigInteger.inc(): BigInteger = this
