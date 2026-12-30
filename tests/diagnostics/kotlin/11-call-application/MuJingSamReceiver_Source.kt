//! verdict: kotlinc 2.5.0 accept h=7a4edbdee9601a23
//! language-version: 2.2
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package probe
class PointerScope { fun event(): Int = 1 }
fun interface EventHandler { suspend fun PointerScope.invoke() }
fun pointerInput(key: Any, eventHandler: EventHandler): Unit = TODO()
suspend fun PointerScope.detectTapGestures(action: (Int) -> Unit = {}) { action(event()) }
fun use() { pointerInput(Unit) { detectTapGestures { event -> check(event > 0) } } }

fun interface Mapper<S, T> { fun S.mapper(i: Int): T }
fun <S, T> apply(scope: S, mapper: Mapper<S, T>): T = TODO()
fun <S> typed(scope: S): Pair<S, Int> = apply(scope) { i -> this to i }
fun explicit(): EventHandler = EventHandler { detectTapGestures { event -> check(event > 0) } }
fun explicitMapper(): Mapper<PointerScope, Int> = Mapper { i -> event() + i }
