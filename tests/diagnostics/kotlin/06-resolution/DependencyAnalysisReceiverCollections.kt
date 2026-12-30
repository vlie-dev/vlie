//! verdict: kotlinc 2.4.21 accept h=8c62546d075b1831
//! language-version: 2.1
//! api-version: 2.1
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: DagpCollections.kt =====
package probe
class Usage
fun MutableMap<String, MutableSet<Usage>>.addUsage(key: String) {
  val usage = Usage()
  merge(key, mutableSetOf(usage)) { acc, inc -> acc.apply { addAll(inc) } }
}
class Artifact(val id: String)
class PhysicalArtifact(val id: String) : Comparable<PhysicalArtifact> {
  override fun compareTo(other: PhysicalArtifact) = id.compareTo(other.id)
  companion object { fun of(artifact: Artifact): PhysicalArtifact? = PhysicalArtifact(artifact.id) }
}
fun physicalArtifacts(artifacts: Sequence<Artifact>): Set<PhysicalArtifact> {
  return artifacts.filterNotOpaque().mapNotNull {
    try { PhysicalArtifact.of(it) } catch (_: IllegalArgumentException) { null }
  }.toSortedSet()
}
// ===== file: DagpExtensions.kt =====
package probe
internal fun Sequence<Artifact>.filterNotOpaque() = filterNot { it.id.isEmpty() }
