//! tests: K21002 overloaded-binary-class
//! expect: none
//! options: -P plugin:org.jetbrains.kotlin.assignment:annotation=java.lang.FunctionalInterface
//! verdict: kotlinc 2.4.20 accept h=e705cb57ba26e3a0
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// The annotation is read from a class file of the JDK.
class Holder(val task: Runnable)
fun Runnable.assign(value: String) {}
fun configure(holder: Holder) {
    holder.task = "a"
}
