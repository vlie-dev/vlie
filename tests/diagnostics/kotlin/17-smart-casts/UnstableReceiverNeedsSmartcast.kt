//! verdict: kotlinc 2.4.20 reject h=3028247dedc2ce7a SMARTCAST_IMPOSSIBLE@13:17 SMARTCAST_IMPOSSIBLE@14:17 SMARTCAST_IMPOSSIBLE@15:17 SMARTCAST_IMPOSSIBLE@18:17 SMARTCAST_IMPOSSIBLE@21:17 SMARTCAST_IMPOSSIBLE@22:17 UNSAFE_CALL@30:21 UNRESOLVED_REFERENCE@35:23
// Neither a member nor an extension takes the declared type of the receiver.
class Holder(var name: String?, var value: Any?, var list: List<Int>?)

fun String.shout(): String = uppercase()

fun String?.orBlank(): String = this ?: ""

val String.size: Int get() = length

fun members(holder: Holder) {
    if (holder.name != null) {
        println(holder.name.shout()) //~ K17001 receiver-needs-smartcast
        println(holder.name.size) //~ K17001 receiver-needs-smartcast
        println(holder.name.length) //~ K17001 receiver-needs-smartcast
    }
    if (holder.value is String) {
        println(holder.value.orBlank()) //~ K17001 receiver-needs-smartcast
    }
    if (holder.list != null) {
        println(holder.list.size) //~ K17001 receiver-needs-smartcast
        println(holder.list[0]) //~ K17001 receiver-needs-smartcast
    }
}

fun capturedLocals(start: String?, given: Any) {
    var name = start
    val clear = { name = null }
    if (name != null) {
        println(name.shout()) //~ K17005 receiver-needs-smartcast
    }
    var value = given
    val reset = { value = 1 }
    if (value is String) {
        println(value.length) //~ K17005 receiver-needs-smartcast
    }
    clear()
    reset()
}
