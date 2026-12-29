//! tests: J09003 class-after-the-first-bound
//! verdict: javac 27.0.1.1 reject h=37365dba1200603b compiler.err.intf.expected.here@10:36
// A class after a type variable's first bound makes javac drop the whole
// bound, so no type argument is checked against it.
class Bounds {
    interface I {}
    class A implements I {}
    class B implements I {}

    static class Box<Z extends A & B> {}
    //~^ J14009

    Box<A> classes;
    Box<String> unrelated;
}
