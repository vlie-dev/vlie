//! tests: K17003 class-delegation-before-2-3
//! language-version: 2.2
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=058050d95120973d DEPRECATED_SMARTCAST_ON_DELEGATED_PROPERTY@14:36
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
interface HasName {
    val name: String?
}

class Forwarding(inner: HasName) : HasName by inner

fun length(value: Forwarding): Int {
    if (value.name != null) return value.name.length
    return 0
}
