//! verdict: kotlinc 2.4.20 reject h=ab9feb43a6aee9f4 UNRESOLVED_REFERENCE@3:25 UNRESOLVED_REFERENCE@3:51
//! tests: K06001 unresolved-type-argument
fun collect(items: List<Gadget>, out: Map<String, Sprocket>) {
                     // ^^^^^^ K06001
                                               // ^^^^^^^^ K06001
    val size: Int = 0
}
