//! tests: K06011 implicit-dispatch-extension-property-call
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=1385ef400f37884e
//! from: kotlin/compiler/testData/diagnostics/tests/resolve/invoke/invokeAsExtension.kt
class Action
operator fun Action.invoke(): String = ""
interface Subject
interface Dispatcher {
    val Subject.action: Action
}

fun use(dispatcher: Dispatcher, subject: Subject) {
    with(dispatcher) {
        val explicit: String = subject.action()
        with(subject) {
            val implicit: String = action()
        }
        fun Subject.action(): Int = 1
        val closer: Int = subject.action()
        with(subject) {
            val closerImplicit: Int = action()
        }
    }
}

interface NearDispatcher {
    val Subject.action: () -> Int
}
interface MemberSubject : Subject {
    fun action(): Int
}
interface InheritedDispatcher : Dispatcher

fun competing(dispatcher: InheritedDispatcher, nearer: NearDispatcher, subject: Subject, member: MemberSubject) {
    with(dispatcher) {
        val inherited: String = subject.action()
        val property: Action = subject.action
        val memberWins: Int = member.action()
        with(nearer) {
            val nearest: Int = subject.action()
            with(subject) {
                val nearestImplicit: Int = action()
            }
        }
    }
}

fun inapplicable(dispatcher: Dispatcher, subject: Subject) {
    with(dispatcher) {
        fun Subject.action(x: Int): Int = x
        val propertyWins: String = subject.action()
    }
}

interface IncompatibleDispatcher {
    val String.action: () -> Int
}

fun skipInapplicableDispatch(dispatcher: Dispatcher, incompatible: IncompatibleDispatcher, subject: Subject) {
    with(dispatcher) {
        with(incompatible) {
            val explicit: String = subject.action()
            with(subject) {
                val implicit: String = action()
            }
        }
    }
}
