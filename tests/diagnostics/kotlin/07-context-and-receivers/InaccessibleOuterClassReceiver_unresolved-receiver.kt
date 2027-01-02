//! tests: K07004 unresolved-receiver
//! verdict: kotlinc 2.5.0 reject h=943a796a629febda UNRESOLVED_REFERENCE@9:13 INACCESSIBLE_OUTER_CLASS_RECEIVER@9:35 INACCESSIBLE_OUTER_CLASS_RECEIVER@11:30
// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class Outer {
    val value = 1

    class Nested {
        fun Missing.extension() = value //~ K07004
        //  ^^^^^^^ K06001
        fun String.known() = value //~ K07004
    }
}
