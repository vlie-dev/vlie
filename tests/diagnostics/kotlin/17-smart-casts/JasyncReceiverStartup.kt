//! verdict: kotlinc 2.5.0 reject h=78efeca1332ed2e1 SMARTCAST_IMPOSSIBLE@18:15
//! tests: K17007 nullable-extension-on-cross-module-pair-property
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun write(text: String) {}
class Startup(val parameters: List<Pair<String, Any?>>)
fun encode(startup: Startup) {
    startup.parameters.forEach { pair ->
        if (pair.second != null) {
            write(pair.first)
            write(pair.second.toString())
        }
    }
}
fun invalid(pair: Pair<String, String?>) {
    if (pair.second != null) {
        write(pair.second) //~ K17007
    }
}
