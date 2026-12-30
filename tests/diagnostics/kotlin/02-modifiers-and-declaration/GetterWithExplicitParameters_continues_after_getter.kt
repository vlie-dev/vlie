//! verdict: kotlinc 2.5.0 reject h=a78c7249deafae86 MUST_BE_INITIALIZED_OR_BE_ABSTRACT@3:5 SYNTAX@4:13 SYNTAX@4:19 SYNTAX@4:19
class Holder {
    val x: Int
        get(a: Int) = 1
        // ^^^^^^^^ K02018 continues-after-getter
    val ok: Int = 2
}
