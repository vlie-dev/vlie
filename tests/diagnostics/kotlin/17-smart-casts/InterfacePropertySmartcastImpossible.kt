//! verdict: kotlinc 2.4.20 reject h=e71c498299834e70 SMARTCAST_IMPOSSIBLE@7:36 SMARTCAST_IMPOSSIBLE@13:52
// A property of an interface is open: an implementation can give it a getter.
interface Named {
    val name: Any

    fun own(): Int {
        if (name is String) return name.length
                                // ^ K17004 interface-property
        return 0
    }
}

fun through(n: Named): Int = if (n.name is String) n.name.length else 0
                                                // ^ K17004 interface-property
