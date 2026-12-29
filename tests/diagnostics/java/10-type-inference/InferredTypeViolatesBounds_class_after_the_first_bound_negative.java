//! tests: J10003 class-after-the-first-bound
//! verdict: javac 27.0.1.1 reject h=5d01008253d4b72c compiler.err.intf.expected.here@12:20 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@20:17
// A class after a type variable's first bound makes javac drop the whole
// bound, so `Z` is inferred from the arguments alone, with no bound to
// violate, and only a use of the result can mismatch.
class Bounds {
    interface I1 {}
    interface I2 {}
    class A implements I1, I2 {}
    class B implements I1, I2 {}

    <Z extends A & B> Z m(Z z1, Z z2) { return null; }
    //~^ J14009

    Object accepted() {
        return m(new A(), new B());
    }

    <T extends I1 & I2> T mismatched() {
        return m(new A(), new B());
        //~^ J08001
    }
}
