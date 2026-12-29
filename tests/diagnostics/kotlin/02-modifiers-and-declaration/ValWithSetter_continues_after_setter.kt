//! verdict: kotlinc 2.4.20 reject h=0be1def38aac7f09 VAL_WITH_SETTER@5:9
class Holder {
    val x: Int
        get() = 1
        set(v) {} //~ K02012 continues-after-setter
    val ok: Int = 2
}
