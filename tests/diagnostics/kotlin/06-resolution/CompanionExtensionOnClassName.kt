//! verdict: kotlinc 2.4.20 reject h=012c3527f8196086 UNRESOLVED_REFERENCE_WRONG_RECEIVER@15:52
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
package c13

class Config {
    companion object
}

fun Config.Companion.create(a: Int, b: Int = 0): Config = Config()
fun Config.Companion.fromCode(code: String): Config = Config()

fun use(): Config = Config.create(1)
fun useCode(): Config = Config.fromCode("a")
fun wrongReceiver(config: Config): Config = config.create(1) //~ K06011 extension-of-another-receiver
