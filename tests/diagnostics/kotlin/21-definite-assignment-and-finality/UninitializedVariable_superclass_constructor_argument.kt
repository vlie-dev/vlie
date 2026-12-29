//! tests: K21001 superclass-constructor-argument
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// The instance doesn't exist yet: the read is K24005 alone.
open class Base(val x: Int)

class Derived : Base(size) { //~ K24005
    val size: Int = 1
}
