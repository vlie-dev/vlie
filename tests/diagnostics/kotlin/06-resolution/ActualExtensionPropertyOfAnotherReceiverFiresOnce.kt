//! verdict: kotlinc 2.4.20 reject h=c9656cc3bf92f702 UNRESOLVED_REFERENCE_WRONG_RECEIVER@20:27
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: common/Declarations.kt =====
// MODULE: common
package p

class Reader
class Writer

expect val Writer.buffered: Int

// ===== file: jvm/Declarations.kt =====
// MODULE: jvm -> refines:common
package p

actual val Writer.buffered: Int get() = 0

fun f(r: Reader): Int = r.buffered //~ K06011
