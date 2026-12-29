//! verdict: kotlinc 2.4.20 reject h=2fb44076d5567801 INAPPLICABLE_LATEINIT_MODIFIER@3:5
class Holder {
    lateinit val name: String //~ K02016 lateinit-val
}
