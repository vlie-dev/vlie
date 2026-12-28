//! tests: K13008 var-narrowed
//! verdict: kotlinc 2.4.20 reject h=8136f985ce0075fb VAR_TYPE_MISMATCH_ON_OVERRIDE@9:24
interface Holder {
    var item: Any
    val view: Any
}

class Narrowed : Holder {
    override var item: String = ""
    //           ^^^^ K13008
    override val view: String = ""
}
