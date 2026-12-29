//! verdict: kotlinc 2.4.20 reject h=56e6a29b932ccd75 UNRESOLVED_LABEL@8:20
//! tests: K06002 return-label-mismatch-on-receiver-call
class Box

fun Box.each(block: () -> Unit) {}

fun f(b: Box) {
    b.each { return@map }
                // ^^^^ K06002
}
