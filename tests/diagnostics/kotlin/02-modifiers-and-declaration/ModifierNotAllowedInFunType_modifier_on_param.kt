//! verdict: kotlinc 2.5.0 reject h=f451340110545690 UNSUPPORTED@2:23
typealias Callback = (vararg x: Int) -> Unit
                   // ^^^^^^ K02003 modifier-on-param
