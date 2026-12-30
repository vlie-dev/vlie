//! verdict: kotlinc 2.5.0 accept h=b2ef59ff81424201
//! language-version: 2.2
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package probe
class LazyItemScope
interface LazyListScope {
    fun items(count: Int, key: ((Int) -> Any)? = null, contentType: (Int) -> Any? = { null }, itemContent: LazyItemScope.(Int) -> Unit)
}
fun <T> LazyListScope.items(items: List<T>, key: ((T) -> Any)? = null, contentType: (T) -> Any? = { null }, itemContent: LazyItemScope.(T) -> Unit) {}
fun <T> LazyListScope.items(items: Array<T>, key: ((T) -> Any)? = null, contentType: (T) -> Any? = { null }, itemContent: LazyItemScope.(T) -> Unit) {}
fun lazyColumn(content: LazyListScope.() -> Unit) {}
class Voice(val name: String)
fun use(tracks: List<Pair<Int,String>>, voices: List<Voice>, files: Array<java.io.File>) {
    lazyColumn {
        items(tracks) { (id, desc) -> check(id > 0 && desc.isNotEmpty()) }
        items(voices) { voice -> check(voice.name.isNotEmpty()) }
        items(files) { file -> check(file.nameWithoutExtension.isNotEmpty()) }
    }
}
fun explicit(scope: LazyListScope, tracks: List<Pair<Int, String>>) {
    scope.items(tracks) { (id, desc) -> check(id > 0 && desc.isNotEmpty()) }
    scope.items(3) { index -> check(index >= 0) }
}
fun memberStillWins() { lazyColumn { items(3) { index -> check(index >= 0) } } }
