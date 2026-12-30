//! verdict: kotlinc 2.4.20 reject h=8d7dca175336c2bc UNRESOLVED_REFERENCE@5:27
//! tests: K06004 unresolved-member-of-interface-name
interface Codec

fun encode(): Int = Codec.MAGIC
                 // ^^^^^^^^^^^ K06004
