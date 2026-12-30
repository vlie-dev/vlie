//! verdict: kotlinc 2.4.20 reject h=a7139f4719f4d0ae UNRESOLVED_REFERENCE@4:30 HAS_NEXT_MISSING@8:18 NEXT_MISSING@8:18
//! tests: K06015 unknown-receiver
class IterableWithUnknownIterator {
    operator fun iterator(): Missing = TODO() //~ K06001
}

fun use(value: IterableWithUnknownIterator) {
    for (item in value) {}
}
