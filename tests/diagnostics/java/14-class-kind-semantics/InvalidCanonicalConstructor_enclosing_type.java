//! verdict: javac 27.0.1.1 reject h=0877653a6b2fea08 compiler.err.invalid.canonical.constructor.in.record(compiler.misc.canonical,-)@6:39
// A canonical constructor's component type includes enclosing arguments.
class Box<T> { class Member<U> {} }
class Left {} class Right {}
record WrongCtor(Box<Left>.Member<Left> x) {
    WrongCtor(Box<Right>.Member<Left> x) { this.x = null; }
//~^ J14012 canonical-record-ctor-enclosing-type
}
