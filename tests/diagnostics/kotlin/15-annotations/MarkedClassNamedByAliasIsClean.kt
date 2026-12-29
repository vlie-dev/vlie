//! tests: K15001 alias-receiver
//! varies: the receiver's type is declared as an alias of the marked class, or of a class that opts in.
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=c875358dd076fda6
@RequiresOptIn
annotation class Marker

open class Base {
    val size = 1

    fun run(): Int = 1
}

@Marker
class Marked : Base() {
    fun own(): Int = 1
}

@Marker
interface Contract {
    fun check(): Int = 1
}

@OptIn(Marker::class)
class Accepted : Contract

@OptIn(Marker::class)
typealias MarkedAlias = Marked

typealias AcceptedAlias = Accepted

@OptIn(Marker::class)
class Holder(val aliased: MarkedAlias, val absent: MarkedAlias?, val accepted: AcceptedAlias) {
    fun make(): MarkedAlias = aliased
}

@OptIn(Marker::class)
fun top(holder: Holder): MarkedAlias = holder.aliased

fun ofProperty(holder: Holder): Int = holder.aliased.run() + holder.aliased.size + holder.aliased.own()

fun ofNullable(holder: Holder): Int = holder.absent?.own() ?: holder.absent!!.run()

fun ofCall(holder: Holder): Int = holder.make().own() + top(holder).own()

fun ofLocal(holder: Holder): Int {
    val inferred = holder.aliased
    val copy = inferred
    return inferred.own() + copy.own()
}

fun ofAccepted(holder: Holder): Int = holder.accepted.check()

fun implicitAccepted(accepted: AcceptedAlias): Int = with(accepted) { check() }
