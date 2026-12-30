//! verdict: kotlinc 2.5.0 reject h=f6bf9c98eabfc73f UNRESOLVED_REFERENCE@8:15
//! tests: K06006 local
class Registry {
    class Key
}

fun lookup(r: Registry) {
    val k = r.Key
         // ^^^^^ K06006
}
