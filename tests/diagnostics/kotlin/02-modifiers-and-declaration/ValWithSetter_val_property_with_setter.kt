//! verdict: kotlinc 2.4.20 reject h=c4cc98222dee7d1d VAL_WITH_SETTER@5:9
class Holder {
    val x: Int
        get() = 1
        set(v) {} //~ K02012 val-property-with-setter
}
