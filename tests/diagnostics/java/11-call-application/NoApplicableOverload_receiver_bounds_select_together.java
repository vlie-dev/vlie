//! tests: J11002 receiver-bounds-select-together
//! verdict: javac 27.0.1.1 reject h=6dac3b5a4a3f0402 compiler.err.cant.apply.symbols(-,kindname.method)@12:10 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@16:13
// A receiver typed by a type variable with two bounds has the members of
// both (JLS 4.4, 4.9): a call no method of either takes is one selection
// among them all, javac's `cant.apply.symbols`, and a call only one of them
// takes the argument count of is that method's argument mismatch.
class Bounds {
    interface A { void m(int a); }
    interface B { void m(int a, int b); }

    <T extends A & B> void tooMany(T t) {
        t.m(1, 2, 3); //~ J11002 receiver-bounds-select-together
    }

    <T extends A & B> void mismatch(T t) {
        t.m("x"); //~ J11003 receiver-bounds-select-together
    }
}
