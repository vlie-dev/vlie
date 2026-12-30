//! tests: K10006 nearest-invoked-value
//! verdict: kotlinc 2.4.20 reject h=47fc8f50363b4522 UNRESOLVED_REFERENCE@22:34 UNRESOLVED_REFERENCE@29:16 UNRESOLVED_REFERENCE@36:12 UNRESOLVED_REFERENCE@40:12 UNRESOLVED_REFERENCE@48:16 UNRESOLVED_REFERENCE@50:12 UNRESOLVED_REFERENCE@60:12 UNRESOLVED_REFERENCE@62:12 UNRESOLVED_REFERENCE@67:19 UNRESOLVED_REFERENCE@74:12 UNRESOLVED_REFERENCE@82:15 UNRESOLVED_REFERENCE@96:17 UNRESOLVED_REFERENCE@98:24 UNRESOLVED_REFERENCE@100:24 UNRESOLVED_REFERENCE@103:21 INVISIBLE_REFERENCE@109:12 INVISIBLE_REFERENCE@111:9 INVISIBLE_REFERENCE@113:5 INVISIBLE_REFERENCE@114:30 UNRESOLVED_REFERENCE@128:18 UNRESOLVED_REFERENCE@130:18 UNRESOLVED_REFERENCE@137:14 UNRESOLVED_REFERENCE@139:17 UNRESOLVED_REFERENCE@149:16 UNRESOLVED_REFERENCE@153:16 UNRESOLVED_REFERENCE@159:15 UNRESOLVED_REFERENCE@160:12 UNRESOLVED_REFERENCE@163:15 UNRESOLVED_REFERENCE@164:12 UNRESOLVED_REFERENCE@175:19 INITIALIZER_TYPE_MISMATCH@179:23
// The lambda of a call takes its parameter type from the callee the scopes
// around the call give it: a value's `invoke` or a function, whichever is
// nearer, and the function where one class has both.
class One {
    fun one() = 1
}
class Two {
    fun two() = 2
}
class Take<K> {
    operator fun invoke(f: (K) -> Unit) {}
}

class Context {
    fun m(f: (One) -> Unit) {}
}
class Around(val m: Take<Two>) {
    fun nearerReceiver() {
        with(Context()) { m { it.one() } }
        with(Context()) { m { it.two() } } //~ K06004
    }
}
class Both(val m: Take<Two>) {
    fun m(f: (One) -> Unit) {}
    fun functionFirst() {
        m { it.one() }
        m { it.two() } //~ K06004
    }
}

fun m(f: (One) -> Unit) {}
fun nearerValue(m: Take<Two>) {
    m { it.two() }
    m { it.one() } //~ K06004
}
fun noInvoke(m: String) {
    m { it.one() }
    m { it.two() } //~ K06004
}

// An extension `invoke` comes after every function that takes the lambda.
class Later
operator fun Later.invoke(f: (Two) -> Unit) {}
fun extensionInvoke(later: Later, m: Later) {
    later { it.two() }
    later { it.one() } //~ K06004
    m { it.one() }
    m { it.two() } //~ K06004
}

// What the body can't access gives way to the function further out.
class Secret(private val m: Take<Two>) {
    private fun n(f: (Two) -> Unit) {}
}
fun n(f: (One) -> Unit) {}
fun hiddenMembers(secret: Secret) = with(secret) {
    m { it.one() }
    m { it.two() } //~ K06004
    n { it.one() }
    n { it.two() } //~ K06004
}
fun Secret.m(f: (One) -> Unit) {}
fun hiddenOnReceiver(secret: Secret) {
    secret.m { it.one() }
    secret.m { it.two() } //~ K06004
}
class Closed {
    private operator fun invoke(f: (Two) -> Unit) {}
}
fun hiddenInvoke(m: Closed) {
    m { it.one() }
    m { it.two() } //~ K06004
}
class HalfClosed {
    private operator fun invoke(f: (Two) -> Unit, n: Int = 0) {}
    operator fun invoke(f: (One) -> Unit) {}
}
fun accessibleInvoke(half: HalfClosed) {
    half { it.one() }
    half { it.two() } //~ K06004
}

// A member the body can't access comes after the extensions too.
class Hidden(private val p: Take<Two>) {
    private operator fun invoke(f: (Two) -> Unit) {}
    private fun member(f: (Two) -> Unit) {}
    private fun only(f: (Two) -> Unit) {}
}
operator fun Hidden.invoke(f: (One) -> Unit) {}
fun Hidden.member(f: (One) -> Unit) {}
class Keeper(val hidden: Hidden)
fun hiddenBesideExtension(hidden: Hidden, keeper: Keeper) {
    hidden { it.one() }
    hidden { it.two() } //~ K06004
    hidden.member { it.one() }
    hidden.member { it.two() } //~ K06004
    keeper.hidden { it.one() }
    keeper.hidden { it.two() } //~ K06004
    with(hidden) {
        member { it.one() }
        member { it.two() } //~ K06004
    }
}

// Where nothing else takes the call, it still types the lambda.
fun nothingElse(hidden: Hidden, closed: Closed) {
    hidden.only { it.two() } //~ K04002
    with(hidden) {
        only { it.two() } //~ K04002
    }
    closed { it.two() } //~ K04002
    listOf(closed).forEach { it { it.two() } } //~ K04002
}

// A property of a receiver, and a function of its name that takes the lambda
// where the property's `invoke` doesn't, or the other way round.
class Numbered {
    operator fun invoke(x: Int) {}
}
class Named(val m: Numbered, val s: Take<Two>) {
    fun s() {}
}
fun Named.m(f: (One) -> Unit) {}
fun shapes(named: Named) {
    named.m { it.one() }
    named.m { it.two() } //~ K06004
    named.s { it.two() }
    named.s { it.one() } //~ K06004
}

// The receiver written before the dot is no argument of the value too.
fun Int.g(n: Int, f: (One) -> Unit) {}
fun written(g: Int.((Two) -> Unit) -> Unit) {
    1.g { it.two() }
    1.g { it.one() } //~ K06004
    1.g(2) { it.one() }
    1.g(2) { it.two() } //~ K06004
}

// A property that nothing invokes hides neither an extension of its class nor
// a property of the class around the extension.
class Inner(val m: String, val k: String)
fun Inner.k(f: (One) -> Unit) {}
class Outer(val m: Take<Two>, val k: Take<Two>) {
    fun Inner.outerProperty() {
        m { it.two() }
        m { it.one() } //~ K06004
    }
    fun Inner.innerExtension() {
        k { it.one() }
        k { it.two() } //~ K06004
    }
}

class Holder(val sink: Take<One>, val f: ((One) -> Unit) -> Unit)
fun Holder.extended() {
    sink { it.two() } //~ K06004
    f { it.two() } //~ K06004
}
fun literal(holder: Holder) = with(holder) {
    sink { it.two() } //~ K06004
    f { it.two() } //~ K06004
}

// A property inherited from a generic class has the subclass's arguments.
open class Base<K> {
    val sink: Take<K> = Take()
    val f: (K) -> List<K> = { listOf(it) }
}
class Derived(val o: One) : Base<One>() {
    fun lambda() {
        sink { it.one() }
        sink { it.two() } //~ K06004
    }
    fun result(): Int = f(o)[0].one()
    fun wrong() {
        val s: String = f(o)
                     // ^^^^ K08001 initializer-type
    }
}
