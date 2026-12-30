//! tests: K06004 class-file-property-jvm-getter-siblings
//! verdict: kotlinc 2.4.20 reject h=b793892aa9e59bd7 UNRESOLVED_REFERENCE@13:15 UNRESOLVED_REFERENCE@26:7 UNRESOLVED_REFERENCE@28:7
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
package r03

import java.io.File
import kotlin.reflect.KClass
import kotlin.time.Duration

abstract class SubKClass : KClass<String> {
    fun badSuper() {
        super.getSimpleName()
//      ^ K06004
    }
}

class SubFile : File("a") {
    fun javaSuperGetter(): String? = super.getName()
}

fun siblingsAndControls(k: KClass<*>, p: Pair<String, Int>, d: Duration) {
    val c: () -> String? = k::simpleName
    val e: () -> String = p::first
    val f: (File) -> String? = File::getName
    p.`copy$default`()
//  ^ K06004
    d.`plus-LRDsOJo`(d)
//  ^ K06004
    val ok: Duration = d.plus(d)
}
