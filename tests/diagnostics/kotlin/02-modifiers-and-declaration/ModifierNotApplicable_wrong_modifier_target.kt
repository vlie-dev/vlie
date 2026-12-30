//! verdict: kotlinc 2.4.20 reject h=e99955ea85aa247f WRONG_MODIFIER_TARGET@2:13
class Plain(private data: Int)
//          ^^^^^^^ K02011 wrong-modifier-target
class Property(private val data: Int) {
    val twice: Int = data + data
}
