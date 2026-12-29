//! verdict: kotlinc 2.4.20 reject h=9a906813aaa326a3 INAPPLICABLE_LATEINIT_MODIFIER@3:5
class Holder {
    lateinit var name: String = "a" //~ K02017 lateinit-var-with-initializer
}
