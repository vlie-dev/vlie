//! verdict: kotlinc 2.4.20 reject h=282fc13ea9c35a14 UNSAFE_CALL@8:9 UNSAFE_CALL@12:9 UNSAFE_CALL@16:9 UNRESOLVED_REFERENCE@30:12 UNSAFE_CALL@35:13 UNRESOLVED_REFERENCE@50:6
// A local variable is smart cast to the type of the value written last, and
// an initializer casts none that states its type.
class V { operator fun inc(): V = this }

fun assigned(p: String?, v: V, any: Any, c: Boolean) {
    var text: String? = p
    text.length //~ K12004 before-the-write
    text = "x"
    text.length
    text = p
    text.length //~ K12004 nullable-value
    text = p ?: ""
    text.length
    text = null
    text.length //~ K12004 null

    var value: Any = any
    value = v
    value++
    value++
    value = 1
    value += 1
    val sum: Int = value + 1

    var branch: Any = any
    if (c) branch = 1 else branch = 2
    branch + 1
    if (c) branch = v
    branch + 1 //~ K06004 one-branch

    var loop: String? = "x"
    loop = "y"
    while (c) {
        loop.length //~ K12004 written-in-the-loop
        loop = p
    }

    var call: (() -> Unit)? = null
    call = { }
    call()

    var long: Long? = null
    long = 1
    long.toInt()
}

fun initialized() {
    var c: Any = 't'
    c++ //~ K06004 stated-type
    c = 't'
    c++
}

fun joinedAssignments(c: Boolean) {
    var joined: Any = "x"
    if (c) joined = "y" else joined = 1
    val serializable: java.io.Serializable = joined
    val comparable: Comparable<*> = joined
}
