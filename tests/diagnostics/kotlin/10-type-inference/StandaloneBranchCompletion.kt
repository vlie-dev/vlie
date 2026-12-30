//! tests: K10003 standalone-branch-completion
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=d5160de50d636a27
fun <T> materialize(): T = TODO()
fun <T : Any> nullable(): T? = null
open class View
fun <T : View> find(): T? = null
fun test(flag: Boolean) {
    val fromIf = if (flag) materialize() else true
    val fromElvis = nullable<Int>() ?: nullable()
    val mixed = find<View>() ?: find() ?: run {}
    val checkedBoolean: Boolean = fromIf
    val checkedNullable: Int? = fromElvis
}
