//! verdict: kotlinc 2.4.20 reject h=1a6d2be64ff12656 UNRESOLVED_REFERENCE@7:21
//! tests: K06006 nested-class-via-this-instance
class Outer {
    class Nested

    fun make(): Any {
        return this.Nested
            // ^^^^^^^^^^^ K06006
    }
}
