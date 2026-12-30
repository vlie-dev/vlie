//! verdict: kotlinc 2.4.21 reject h=73fd51cad12aef6b UNRESOLVED_REFERENCE@39:46
//! language-version: 2.0
//! api-version: 2.0
//! tests: K06004 missing-sequence-member
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package probe
class Node(val links: List<Node>, val name: String)
fun <T : Any> unique(seed: T?, next: (T) -> T?): Sequence<T> = TODO()
fun <T : Any> overloaded(seed: T?, next: (T) -> T?): Sequence<T> = TODO()
fun <T : Any> overloaded(seedFunction: () -> T?, next: (T) -> T?): Sequence<T> = TODO()
fun sequence(initial: Node, find: (String) -> Node?): Sequence<Node> =
    generateSequence(sequenceOf(initial)) { configs ->
        configs.flatMap { it.links }.mapNotNull { find(it.name) }.takeIf { it.iterator().hasNext() }
    }.flatten().distinct()

fun one(initial: Node, find: (String) -> Node?): Sequence<Node> =
    unique(sequenceOf(initial)) { configs ->
        configs.flatMap { it.links }.mapNotNull { find(it.name) }.takeIf { it.iterator().hasNext() }
    }.flatten().distinct()

fun two(initial: Node, find: (String) -> Node?): Sequence<Node> =
    overloaded(sequenceOf(initial)) { configs ->
        configs.flatMap { it.links }.mapNotNull { find(it.name) }.takeIf { it.iterator().hasNext() }
    }.flatten().distinct()

fun <T : Any> onlyFunction(seedFunction: () -> T?, next: (T) -> T?): Sequence<T> = TODO()
fun fromFunction(seed: () -> Sequence<Node>?): Sequence<Node> =
    onlyFunction(seed) { configs -> configs.flatMap { it.links } }.flatten()

class Producer : () -> Sequence<Node>? {
    override fun invoke(): Sequence<Node>? = null
}
fun fromImplementation(seed: Producer): Sequence<Node> =
    onlyFunction(seed) { configs -> configs.flatMap { it.links } }.flatten()

fun invalid(initial: Node) =
    generateSequence(initial) { node -> node.missing() } //~ K06004 missing-sequence-member
