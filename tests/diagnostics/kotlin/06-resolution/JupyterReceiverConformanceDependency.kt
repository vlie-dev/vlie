//! verdict: kotlinc 2.5.0 accept h=b39472fc6a2ba9bc
//! language-version: 2.4
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package probe
import java.io.File
import java.util.EnumMap

enum class Type { BINARY, SOURCE }
typealias VersionMap = MutableMap<String, File>
typealias DependencyMap = MutableMap<String, VersionMap>
class Collector {
    private val dependencies = EnumMap<Type, DependencyMap>(Type::class.java)
    fun append(type: Type,key: String, version: String, file: File) {
        val dependencyMap = dependencies.getOrPut(type) { mutableMapOf() }
        val versionsMap = dependencyMap.getOrPut(key) { mutableMapOf() }
        versionsMap[version] = file
    }
}
class ArtifactRequest(val value: String,val location:Any?)
class ResolvedArtifacts
sealed interface Result<out T>
interface Resolver { suspend fun resolve(requests:List<ArtifactRequest>, resolveSources:Boolean): Result<ResolvedArtifacts> }
class ResolverImpl(val resolver:Resolver) {
    suspend fun run(deps:List<String>, resolveSources:Boolean): Result<ResolvedArtifacts> {
        val artifacts = deps.map { ArtifactRequest(it,null) }
        return resolver.resolve(artifacts, resolveSources)
    }
}
