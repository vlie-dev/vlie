//! verdict: kotlinc 2.4.20 reject h=8fd8bee234da11ff ITERATOR_AMBIGUITY@3:15 SYNTAX@3:15 ITERATOR_AMBIGUITY@7:20 SYNTAX@7:20
fun noIterable() {
    for (x in ) {} //~ K01034 missing-iterable
}

fun typedNoIterable() {
    for (x: Int in ) {} //~ K01034 missing-iterable
}
