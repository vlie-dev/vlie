//! tests: K06008 recovery-across-calls
//! tests: K06008 call-tower-review-ambiguity
//! verdict: kotlinc 2.4.20 reject h=a34cd35cb46d35c3 OVERLOAD_RESOLUTION_AMBIGUITY@20:10 OVERLOAD_RESOLUTION_AMBIGUITY@21:5 OVERLOAD_RESOLUTION_AMBIGUITY@24:5 CANNOT_INFER_PARAMETER_TYPE@25:5 OVERLOAD_RESOLUTION_AMBIGUITY@25:18
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
interface A
interface B
class AB : A, B
class Host {
    fun choose(value: A) {}
    fun choose(value: B) {}
}
class Build {
    constructor(value: A)
    constructor(value: B)
}
fun Host.ext(value: A) {}
fun Host.ext(value: B) {}
fun ambiguous(host: Host, both: AB) {
    host.choose(both) //~ K06008
    Build(both) //~ K06008
    fun local(value: A) {}
    fun local(value: B) {}
    local(both) //~ K06008
    with(host) { ext(both) } //~ K06008
}
