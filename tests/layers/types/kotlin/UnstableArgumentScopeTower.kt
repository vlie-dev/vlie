// The call's type tells which `pick` it selects: the one that takes the
// declared type of the argument, however far out it is.
class Holder(var name: String?)

class Near {
    fun pick(text: String): String = text
}

class Far {
    fun pick(value: Any?): Long = 1L
}

fun pick(value: Any?): Int = 1

fun local(holder: Holder) {
    fun pick(text: String): String = text
    if (holder.name != null) {
        val outer = pick(holder.name)
        val near = pick("known")
    }
}

fun receivers(holder: Holder, near: Near, far: Far) {
    if (holder.name != null) {
        with(far) { with(near) { pick(holder.name) } }
        with(near) { pick(holder.name) }
    }
}

fun values(holder: Holder, flag: Boolean) {
    if (holder.name != null) {
        val branch = if (flag) holder.name else "x"
        val kept = holder.name ?: "x"
        val asserted = holder.name!!
        val lambda = holder.name.let { it }
    }
}
