//! tests: K07004 incomplete-classpath
//! varies: the class that can have the member is an extension or lambda receiver
//! workspace-classpath: incomplete
//! compilation: J33061
//! verdict: kotlinc 2.5.0 reject h=1a09df5ca52c341f UNRESOLVED_REFERENCE@13:13 INACCESSIBLE_OUTER_CLASS_RECEIVER@13:35 UNRESOLVED_REFERENCE@14:25 UNRESOLVED_REFERENCE@15:27 INACCESSIBLE_OUTER_CLASS_RECEIVER@15:29 INACCESSIBLE_OUTER_CLASS_RECEIVER@16:30
// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// No standalone verdict: the workspace has an incomplete classpath.
class Outer {
    val value = 1

    class Nested {
        fun Missing.extension() = value
        fun take(block: Missing.() -> Int) = 1
        val lambda = take { value }
        fun String.known() = value //~ K07004
    }
}
