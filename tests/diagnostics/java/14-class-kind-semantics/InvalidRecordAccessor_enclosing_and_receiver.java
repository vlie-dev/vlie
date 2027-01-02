//! verdict: javac 27.0.1.1 reject h=22147066a0073b76 compiler.err.invalid.accessor.method.in.record(compiler.misc.accessor.return.type.doesnt.match,-)@7:36 compiler.err.invalid.accessor.method.in.record(compiler.misc.accessor.return.type.doesnt.match,-)@11:29 compiler.err.invalid.accessor.method.in.record(compiler.misc.accessor.return.type.doesnt.match,-)@15:25 compiler.err.invalid.accessor.method.in.record(compiler.misc.accessor.return.type.doesnt.match,-)@19:17
// Record accessor signatures include the parameterized enclosing class,
// and an explicit receiver is not a value parameter (JLS 8.10.3).
class Box<T> { class Member<U> {} class Plain {} }
class Left {} class Right {}
record WrongAccessor(Box<Left>.Member<Left> x) {
    public Box<Right>.Member<Left> x() { return null; }
//~^ J14013 enclosing-type-arguments
}
record WrongPlainAccessor(Box<Left>.Plain x) {
    public Box<Right>.Plain x() { return null; }
//~^ J14013 enclosing-type-arguments
}
record Generic<T,U>(Box<T>.Plain x) {
    public Box<U>.Plain x() { return null; }
//~^ J14013 enclosing-type-arguments
}
record ReceiverAccessor(int x) {
    public long x(ReceiverAccessor this) { return 0; }
//~^ J14013 explicit-receiver-accessor
}
