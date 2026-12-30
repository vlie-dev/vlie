// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
open class Tag {
    fun tagId(): Int = 1
}

class SubTag : Tag()

open class Other {
    fun code(): Int = 2
}

class SubOther : Other()

class Unrelated

class Key

class PairBox<A, B>(val first: A, val second: B)

class Box<T>(val item: T) {
    operator fun <R : Tag> get(k: R): PairBox<T, R> = PairBox(item, k)
    operator fun <M : Other> get(k: M): M = k
}

fun validBracketAndDirect(box: Box<Key>, t: SubTag, o: SubOther): Int {
    val p1: PairBox<Key, SubTag> = box[t]
    val p2: PairBox<Key, SubTag> = box.get(t)
    val o1: SubOther = box[o]
    val o2: SubOther = box.get(o)
    return p1.second.tagId() + p2.second.tagId() + o1.code() + o2.code()
}

fun invalidBracket(box: Box<Key>, u: Unrelated) {
    box[u]
    //~^ K11003 generic-overloaded-index-get
}

fun invalidDirect(box: Box<Key>, u: Unrelated) {
    box.get(u)
    //~^ K11003 generic-overloaded-get-bound
}
