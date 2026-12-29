//! verdict: kotlinc 2.4.20 reject h=b9842e074220e81d CONFLICTING_OVERLOADS@14:1 CONFLICTING_OVERLOADS@16:1
class Left
class Right

typealias LeftAction = (Left) -> Unit
typealias RightAction = (Right) -> Unit

@JvmName("leftAction")
fun accept(action: LeftAction) {}
@JvmName("rightAction")
fun accept(action: RightAction) {}

@JvmName("aliasAction")
fun conflict(action: LeftAction) {} //~ K05003 same-params
@JvmName("directAction")
fun conflict(action: (Left) -> Unit) {} //~ K05003 same-params
