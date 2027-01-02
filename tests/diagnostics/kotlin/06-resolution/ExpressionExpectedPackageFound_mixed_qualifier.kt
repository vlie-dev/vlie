//! tests: K06010 resolved-qualifier
//! verdict: kotlinc 2.5.0 reject h=66783498b182735f EXPRESSION_EXPECTED_PACKAGE_FOUND@14:19
// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: Library.kt =====
package lib.deep
class Item
// ===== file: Main.kt =====
package app

class Holder { val deep = 1 }
fun shadow(lib: Holder) = lib.deep
fun invalid() {
    val bad = lib.deep //~ K06010 resolved-qualifier
    val good = lib.deep.Item()
}
fun qualified() = lib.deep.Item()
