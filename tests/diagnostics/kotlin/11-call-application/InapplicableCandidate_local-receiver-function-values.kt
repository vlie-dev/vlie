//! tests: K11003 local-receiver-function-values
//! verdict: kotlinc 2.4.20 accept h=af6469dfae719261
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class Builder

fun invokeAll(builder: Builder, calls: List<Builder.() -> Unit>) {
    calls.forEach { builder.it() }
}

fun invokeNamed(builder: Builder, calls: List<Builder.(Int) -> String>): List<String> =
    calls.map { action -> builder.action(42) }
