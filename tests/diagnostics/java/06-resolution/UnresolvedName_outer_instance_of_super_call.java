//! verdict: javac 25.0.5 reject h=378852dce83f45ea compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@11:9
// The outer instance of a qualified superclass constructor invocation is an
// expression of its own, so a name it reads that resolves to nothing is
// reported (JLS 8.8.7.1).
class Outer {
    class Inner {}
}

class Derived extends Outer.Inner {
    Derived() {
        missing.super();
//      ^ J06004 outer-instance-of-super-call
    }
}
