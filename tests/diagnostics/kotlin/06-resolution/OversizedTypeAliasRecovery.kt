//! verdict: kotlinc 2.4.20 accept h=dd080c96aa1b91ce
//! expect: none
// ===== file: defs/Deep.kt =====
package defs

class Pair<A, B>
class Box<T>(val item: T)

typealias C0 = Int
typealias C1 = C0
typealias C2 = C1
typealias C3 = C2
typealias C4 = C3
typealias C5 = C4
typealias C6 = C5
typealias C7 = C6
typealias C8 = C7
typealias C9 = C8
typealias C10 = C9
typealias C11 = C10
typealias C12 = C11
typealias C13 = C12
typealias C14 = C13
typealias C15 = C14
typealias C16 = C15
typealias C17 = C16
typealias C18 = C17
typealias C19 = C18
typealias C20 = C19
typealias C21 = C20
typealias C22 = C21
typealias C23 = C22
typealias C24 = C23
typealias C25 = C24
typealias C26 = C25
typealias C27 = C26
typealias C28 = C27
typealias C29 = C28
typealias C30 = C29
typealias C31 = C30
typealias C32 = C31
typealias C33 = C32
typealias C34 = C33
typealias C35 = C34
typealias C36 = C35
typealias C37 = C36
typealias C38 = C37
typealias C39 = C38
typealias C40 = C39
typealias C41 = C40
typealias C42 = C41
typealias C43 = C42
typealias C44 = C43
typealias C45 = C44
typealias C46 = C45
typealias C47 = C46
typealias C48 = C47
typealias C49 = C48
typealias C50 = C49
typealias C51 = C50
typealias C52 = C51
typealias C53 = C52
typealias C54 = C53
typealias C55 = C54
typealias C56 = C55
typealias C57 = C56
typealias C58 = C57
typealias C59 = C58
typealias C60 = C59
typealias C61 = C60
typealias C62 = C61
typealias C63 = C62
typealias C64 = C63
typealias C65 = C64
typealias C66 = C65
typealias C67 = C66
typealias C68 = C67
typealias C69 = C68
typealias C70 = C69

typealias Twice<T> = Pair<T, T>

// ===== file: use/Use.kt =====
package use

import defs.Box
import defs.C70
import defs.Twice

fun sink(value: Any?): String = value.toString()

fun exerciseBounded(value: C70, other: C70, nested: Twice<Twice<Twice<Twice<Int>>>>): C70 {
    val copy = value
    val same = value == other
    val text = sink(copy)
    val boxed = Box(copy)
    val boxedNested = Box(nested)
    val keep = same && text.length >= 0 && boxed.item == copy && boxedNested.item == nested
    return if (keep) copy else other
}
