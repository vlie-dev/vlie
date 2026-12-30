//! verdict: kotlinc 2.4.21 accept h=7811e9f4921fd0ef
//! language-version: 2.0
//! api-version: 2.0
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package probe
class Project
open class ExtensionRegistry<T> {
    fun registerExtension(project: Project, extension: T) {}
}
interface GenerationExtension {
    companion object : ExtensionRegistry<GenerationExtension>()
}
fun register(project: Project, ext: GenerationExtension) {
    GenerationExtension.registerExtension(project, ext)
}

class ImportPath(val name: String)
class Import(val importPath: ImportPath?)
class SourceFile(val imports: List<Import>)
interface Node
private fun Node.lookup(name: String, importPaths: List<ImportPath>): ImportPath? =
    importPaths.firstOrNull { it.name == name }
fun Node.find(name: String, file: SourceFile): ImportPath? {
    val importPaths = file.imports.mapNotNull { it.importPath }
    return lookup(name, importPaths)
}

internal inline fun <T, R> Array<out T>.flatMapArray(transform: (T) -> Array<R>) =
    flatMapTo(ArrayList()) { transform(it).asIterable() }

interface PairTable<K : Any, V : Any> {
    val keys: Set<K>
    val values: Set<V>
    fun get(key: K): V?
}
interface MutablePairTable<K : Any, V : Any> : PairTable<K, V>
abstract class AbstractPairTable<K : Any, V : Any>(protected open val direct: Map<K, V>) :
    PairTable<K, V>, Map<K, V> by direct {
    override val keys: Set<K> get() = direct.keys
    override val values: Set<V> get() = direct.values.toSet()
    override fun get(key: K): V? = direct[key]
}
class InverseTable<K : Any, V : Any>(direct: MutableMap<K, V>) : AbstractPairTable<K, V>(direct)
class MutableTable<K : Any, V : Any>(override val direct: MutableMap<K, V>) :
    AbstractPairTable<K, V>(direct), MutablePairTable<K, V>
