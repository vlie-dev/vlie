//! verdict: kotlinc 2.5.0 reject h=906f83d6562ebfaf UNRESOLVED_REFERENCE@16:81 UNSAFE_CALL@26:39 UNSAFE_CALL@29:17
//! language-version: 2.4
//! api-version: 2.4
//! tests: K06004 nested-sam-resolver-result
//! tests: K12004 indexed-nullable-mapped-result
//! tests: K11003 nullable-takeif-list-concatenation
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Record(val resolver: Detail.Resolver) {
    class Detail(val label: String) {
        fun interface Resolver { fun resolve(): Detail }
    }
}
fun names(records: List<Record>): List<String> = records.map { it.resolver.resolve().label }
fun invalidNames(records: List<Record>): List<Unit> = records.map { it.resolver.unresolved() } //~ K06004
class Field(val name: String?)
class Node {
    operator fun get(owner: String, field: String): Field? = null
}
fun safeNames(nodes: Sequence<Any>): Sequence<String> = nodes
    .mapNotNull { it as? Node }
    .mapNotNull { it["owner", "field"]?.name }
fun unsafeNames(nodes: Sequence<Any>): Sequence<String> = nodes
    .mapNotNull { it as? Node }
    .mapNotNull { it["owner", "field"].name } //~ K12004
fun unsafeName(node: Node): String? {
    val field: Field? = node["owner", "field"]
    return field.name //~ K12004
}
class Route(val heading: String?, val stops: List<Stop>)
class Stop(val name: String)
fun Route.labels(): List<String> = listOfNotNull(heading.takeIf { stops.isNotEmpty() }) + stops.map { it.name }
