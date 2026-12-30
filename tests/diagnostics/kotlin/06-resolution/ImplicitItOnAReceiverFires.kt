//! verdict: kotlinc 2.4.20 reject h=bd6418aa41331edf ARGUMENT_TYPE_MISMATCH@7:22 UNSAFE_IMPLICIT_INVOKE_CALL@11:24 UNSAFE_IMPLICIT_INVOKE_CALL@15:24 INITIALIZER_TYPE_MISMATCH@19:48 UNRESOLVED_REFERENCE@23:33
class Sink

class Box

fun wrongArgument(all: List<Box.(Int) -> String>, box: Box) {
    all.map { box.it("bad") } //~ K11003 argument-of-it
}

fun unsafeReceiver(all: List<Sink.() -> Unit>, sink: Sink?) {
    all.forEach { sink.it() } //~ K12004 nullable-receiver
}

fun nullableValue(all: List<(Sink.() -> Unit)?>, sink: Sink) {
    all.forEach { sink.it() } //~ K12006 nullable-value
}

fun callbackType(all: List<Sink.((Int) -> Unit) -> Unit>, sink: Sink) {
    all.forEach { sink.it { n -> val x: String = n } } //~ K08001 callback-parameter
}

fun declared(all: List<Sink.() -> Unit>, sink: Sink) {
    all.forEach { block -> sink.it() } //~ K06004 declared-parameter-leaves-no-it
}
