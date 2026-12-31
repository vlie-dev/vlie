//! verdict: kotlinc 2.5.0 reject h=27c2278247ebe2fb UNRESOLVED_REFERENCE@9:24 UNRESOLVED_REFERENCE@10:7 UNRESOLVED_REFERENCE@17:28 UNRESOLVED_REFERENCE@18:7
// Erased class name on nested class access through an instance whose type
// argument failed to resolve: K06006 must display 'Outer.Nested' and
// 'PairBox.Entry' without '<error>' or '<postponed>'.
class Outer<T> {
    class Nested
}

fun singleArg(o: Outer<Missing>) { //~ K06001
    o.Nested() //~ K06006
}

class PairBox<A, B> {
    class Entry
}

fun partialArgs(p: PairBox<Missing, String>) { //~ K06001
    p.Entry() //~ K06006
}
