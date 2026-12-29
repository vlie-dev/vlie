//! verdict: kotlinc 2.4.20 reject h=b23a74c35accb577 WRONG_MODIFIER_TARGET@2:1 WRONG_MODIFIER_TARGET@3:1 WRONG_MODIFIER_TARGET@4:1
const fun badConst() {} //~ K02011 wrong-declaration-kind
lateinit class BadLateinit //~ K02011 wrong-declaration-kind
tailrec class BadTailrec //~ K02011 wrong-declaration-kind
