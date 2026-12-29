//! verdict: kotlinc 2.4.20 reject h=b02a86ff7929a362 INAPPLICABLE_LATEINIT_MODIFIER@3:5
class Holder {
    lateinit var name: String = "a" //~ K02017 continues-after-initializer
    val ok: Int = 1
}
