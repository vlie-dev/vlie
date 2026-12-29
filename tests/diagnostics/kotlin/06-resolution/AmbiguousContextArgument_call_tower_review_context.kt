//! tests: K06017 call-tower-review-context
//! verdict: kotlinc 2.4.20 reject h=b65440b20dbe0fe7 AMBIGUOUS_CONTEXT_ARGUMENT@14:10 AMBIGUOUS_CONTEXT_ARGUMENT@15:18
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class Logger
class Host {
    context(log: Logger)
    fun member(value: Int) {}
}
context(log: Logger)
fun Host.ext(value: Int) {}
context(a: Logger, b: Logger)
fun ambiguous(host: Host) {
    host.member(1) //~ K06017
    with(host) { ext(1) } //~ K06017
}
