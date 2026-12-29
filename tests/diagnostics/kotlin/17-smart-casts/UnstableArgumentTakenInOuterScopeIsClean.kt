//! verdict: kotlinc 2.4.20 accept h=6b2146e986129bc4
//! tests: K17001 outer-scope-takes-declared-type
//! expect: none
// The function that takes the declared type of an argument is called, even
// where a nearer one takes only its narrowed type. The two give different
// types, so each declaration here tells which one the call selects.
class Holder(var name: String?)

fun pick(value: Any?): Int = if (value == null) 0 else 1

fun outerFunction(holder: Holder): Int {
    fun pick(text: String): String = text
    if (holder.name != null) {
        val picked: Int = pick(holder.name)
        return picked + pick("known").length
    }
    return 0
}

class Near {
    fun pick(text: String): String = text
}

class Far {
    fun pick(value: Any?): Long = if (value == null) 0L else 1L
}

fun implicitReceivers(holder: Holder, near: Near, far: Far) {
    if (holder.name != null) {
        with(far) {
            with(near) {
                val picked: Long = pick(holder.name)
                println(picked)
            }
        }
        with(near) {
            val picked: Int = pick(holder.name)
            println(picked)
        }
    }
}

fun Near.choose(value: Any?): Long = if (value == null) 0L else 1L

class Member {
    fun Near.choose(text: String): String = text

    fun extensions(holder: Holder, near: Near) {
        if (holder.name != null) {
            val chosen: Long = near.choose(holder.name)
            println(chosen)
        }
    }
}
