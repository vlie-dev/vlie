//! verdict: javac 27.0.1.1 reject h=13d239a55c8789b9 compiler.err.var.might.not.have.been.initialized@19:9 compiler.err.var.might.not.have.been.initialized@25:9
// The outer instance of a qualified superclass constructor invocation is
// evaluated before the call (JLS 8.8.7.1), so reading a local there that
// isn't definitely assigned is an error, with type arguments or without.
class Outer {
    class Inner {
        Inner() {}

        <T> Inner(T value) {}
    }
}

class Derived extends Outer.Inner {
    Derived(boolean ready) {
        Outer outer;
        if (ready) {
            outer = new Outer();
        }
        outer.super();
//      ^ J21001 outer-instance-of-super-call
    }

    Derived(int size) {
        Outer outer;
        outer.<String>super("x");
//      ^ J21001 outer-instance-of-super-call
    }
}
