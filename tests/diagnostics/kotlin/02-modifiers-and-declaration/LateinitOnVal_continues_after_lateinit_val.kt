//! verdict: kotlinc 2.4.20 reject h=4b8cf40f67231cfe INAPPLICABLE_LATEINIT_MODIFIER@3:5
class Holder {
    lateinit val name: String //~ K02016 continues-after-lateinit-val
    val ok: Int = 1
}
