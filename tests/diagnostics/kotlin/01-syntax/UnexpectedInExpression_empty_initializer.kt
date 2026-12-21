//! at: K01022@26:10
val top =
val ok = 1 //~ K01022 empty-initializer

fun f() =
val afterFun = 1 //~ K01022 empty-initializer

class C(val p: Int = ) {
                  // ^ K01022 empty-initializer
    val prop =
} //~ K01022 empty-initializer

fun g(x: Int = ) {}
            // ^ K01022 empty-initializer

fun local() {
    val x =
    var y = 0
//  ^^^ K01022 empty-initializer
    y =
} //~ K01022 empty-initializer

val delegated by
val afterDelegate = 1 //~ K01022 empty-initializer

val eof =
