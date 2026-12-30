//! verdict: kotlinc 2.4.21 accept h=169b133b2a3e7c49
//! language-version: 2.1
//! api-version: 2.1
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package probe
class LexComparator<T : Comparable<T>> : Comparator<Iterable<T>> {
  override fun compare(a: Iterable<T>?, b: Iterable<T>?): Int = 0
}
class MapSetComparator<K : Comparable<K>, V : Comparable<V>> : Comparator<Map<K, Set<V>>> {
  override fun compare(a: Map<K, Set<V>>?, b: Map<K, Set<V>>?): Int = 0
}
class MapComparator<K : Comparable<K>, V : Comparable<V>> : Comparator<Map<K, V>> {
  override fun compare(a: Map<K,V>?, b: Map<K,V>?): Int = 0
}
data class Row(val name: String, val values: Set<String>, val mapSets: Map<String,Set<String>>, val mappings: Map<String,Int>) : Comparable<Row> {
  override fun compareTo(other: Row): Int = compareBy(Row::name)
    .thenBy(LexComparator()) { it.values }
    .thenBy(MapSetComparator()) { it.mapSets }
    .thenBy(MapComparator()) { it.mappings }
    .thenBy(LexComparator()) { it.values.map(String::length) }
    .compare(this, other)
}
