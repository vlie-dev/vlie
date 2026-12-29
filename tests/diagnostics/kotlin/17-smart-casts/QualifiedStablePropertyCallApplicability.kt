// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
package propcall

class Scope
class Info(val scope: Scope?)
class MutableInfo(var scope: Scope?)

fun consume(scope: Scope) {}

fun collect(info: Info, flag: Boolean) {
    if (info.scope != null) consume(info.scope)
    if (flag && info.scope != null) consume(scope = info.scope)
}

fun unguarded(info: Info) {
    consume(info.scope) //~ K11003
}

fun mutableProperty(info: MutableInfo) {
    if (info.scope != null) consume(info.scope) //~ K17001
}
