//! tests: K06011 extension-property-dispatch-tower
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=e6cffc2db4ea42e5
class Subject
interface Box<T> {
    val Subject.action: () -> T
    val Subject.value: T
    val T.checked: T
}
interface IntBox : Box<Int>
fun direct(b: Box<Int>, s: Subject) = with(b) {
    val a: Int = s.action()
    val v: Int = s.value
    val checked: Int = 1.checked
    with(1) { val check: Int = checked }
    with(s) {
        val a: Int = action()
        val v: Int = value
    }
}
fun inherited(b: IntBox, s: Subject) = with(b) {
    val a: Int = s.action()
    val v: Int = s.value
    val checked: Int = 1.checked
    with(1) { val check: Int = checked }
    with(s) {
        val a: Int = action()
        val v: Int = value
    }
}
interface D { val Subject.action: () -> Int }
fun Subject.action(): String = ""
fun action(): String = ""
fun nearer(d: D, s: Subject) = with(d) {
    val a: Int = s.action()
    with(s) { val b: Int = action() }
}
fun local(d: D, s: Subject, action: Subject.() -> String) = with(d) {
    val a: String = s.action()
    with(s) { val b: String = action() }
    run {
        val action: Subject.() -> String = { "" }
        val b: String = s.action()
    }
    val obj = object { fun call(): String = s.action() }
    val c: String = obj.call()
}
interface Outer { fun Subject.action(): String }
fun nested(o: Outer, d: D, s: Subject) = with(o) {
    with(d) {
        val a: Int = s.action()
        with(s) { val b: Int = action() }
    }
}
class Enclosing {
    fun Subject.action(): String = ""
    fun use(d: D, s: Subject) = with(d) {
        val a: Int = s.action()
        with(s) { val b: Int = action() }
    }
}
class Callable
operator fun Callable.invoke(): Int = 1
interface ExtensionInvoked { val Subject.action: Callable }
fun extensionInvoke(d: ExtensionInvoked, s: Subject) = with(d) {
    val a: String = s.action()
    with(s) { val b: String = action() }
}
interface Far { val Subject.pick: () -> Int }
interface Near { val Subject.pick: String }
interface NullableNear { val Subject.pick: () -> String }
fun skipped(far: Far, near: Near, nullable: NullableNear?, s: Subject) = with(far) {
    with(near) {
        val a: Int = s.pick()
        with(s) { val b: Int = pick() }
    }
    with(nullable) {
        val a: Int = s.pick()
        with(s) { val b: Int = pick() }
    }
}
interface FarArg { val Subject.pickArg: (Int) -> Int }
interface NearArg { val Subject.pickArg: (String) -> String }
fun wrongArgument(far: FarArg, near: NearArg, s: Subject) = with(far) {
    with(near) {
        val a: Int = s.pickArg(1)
        with(s) { val b: Int = pickArg(1) }
    }
}
class MemberCallable { operator fun invoke(): Int = 1 }
interface WithMemberInvoke { val Subject.action: MemberCallable }
fun memberInvoke(d: WithMemberInvoke, s: Subject) = with(d) {
    val a: Int = s.action()
    with(s) { val b: Int = action() }
}
interface Parent { val Subject.anonymous: () -> Int }
fun bodyClasses(s: Subject) {
    with(object : Parent { override val Subject.anonymous: () -> Int get() = { 1 } }) {
        val a: Int = s.anonymous()
        with(s) { val b: Int = anonymous() }
    }
    class Local {
        val Subject.len2: Int get() = 2
        fun read(t: Subject): Int = t.len2
    }
    with(Local()) {
        val a: Int = s.len2
        with(s) { val b: Int = len2 }
    }
}

interface Unqualified { val Subject.bareAction: () -> Int }
fun bareAction(): String = ""
fun unqualified(d: Unqualified, s: Subject) = with(d) {
    with(s) { val a: Int = bareAction() }
}
