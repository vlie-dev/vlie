//! tests: K06001 call-tower-review-cascade
//! verdict: kotlinc 2.4.20 reject h=71d5e34af329904f UNRESOLVED_REFERENCE@7:23 OVERLOAD_RESOLUTION_AMBIGUITY@10:13
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class Known
class W {
    constructor(node: Missing) //~ K06001
    constructor(stub: Known)
}
fun use() { W(Known()) }
