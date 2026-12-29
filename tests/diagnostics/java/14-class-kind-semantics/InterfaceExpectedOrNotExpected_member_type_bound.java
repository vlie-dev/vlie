//! tests: J14009 member-type-as-additional-bound
//! verdict: javac 25.0.5 reject h=a744e0d7d937da79 compiler.err.intf.expected.here@8:24
class Declares<T> {
    interface First {}

    static class T {}

    <U extends First & T> void method() {}
//                     ^ J14009 member-type-as-additional-bound
}
