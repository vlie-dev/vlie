//! verdict: javac 27.0.1.1 reject h=572020cc65fa6ad7 compiler.err.cant.ref.before.ctor.called@9:15 compiler.err.cant.ref.before.ctor.called@11:20 compiler.err.cant.ref.before.ctor.called@11:34 compiler.err.cant.ref.before.ctor.called@14:34 compiler.err.cant.ref.before.ctor.called@16:22
// The qualifying primary and arguments of an explicit superclass
// invocation are evaluated in the early construction context.
class Outer { class Parent { Parent(int n) {} } }
class Child extends Outer.Parent {
    Outer enclosing;
    Outer outer() { return null; }
    static Outer safe() { return null; }
    Child() { this.enclosing.super(0); }
//~^ J24002 qualified-super-invocation
    Child(int n) { outer().super(this.hashCode()); }
//~^ J24002 qualified-super-invocation
//~^^ J24002 qualified-super-invocation
    Child(long n) { safe().super(this.hashCode()); }
//~^ J24002 qualified-super-invocation
    Child(short n) { enclosing.super(0); }
//~^ J24002 qualified-super-invocation
    Child(Outer enclosing) { enclosing.super(0); }
}
