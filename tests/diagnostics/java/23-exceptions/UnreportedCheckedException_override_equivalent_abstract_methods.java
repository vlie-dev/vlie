//! tests: J23001 override-equivalent-abstract-methods-narrow-throws
//! tests: J23001 override-equivalent-abstract-methods-near-miss
//! verdict: javac 27.0.1.1 reject h=ca5b6f59a749875d compiler.err.unreported.exception.need.to.catch.or.throw@41:15 compiler.err.unreported.exception.need.to.catch.or.throw@46:15 compiler.err.unreported.exception.need.to.catch.or.throw@51:15
// A call whose maximally specific methods are abstract with one signature
// throws each type one of them throws that every one's `throws` allows (JLS
// 15.12.2.5, REQ-5764): `test()` for `<T extends A & B>`, and for an
// interface inheriting both, throws nothing, while `A & Io` throws
// `IOException`, `Io & Fnf` throws `FileNotFoundException` and `A` alone
// throws `Exception`.
import java.io.FileNotFoundException;
import java.io.IOException;

class Calls {
    interface A {
        boolean test() throws Exception;
    }

    interface B {
        boolean test();
    }

    interface Io {
        boolean test() throws IOException;
    }

    interface Fnf {
        boolean test() throws FileNotFoundException;
    }

    interface Both extends A, B {}

    <T extends A & B> void both(T t) {
        t.test();
    }

    void inherited(Both b) {
        b.test();
    }

    <T extends A & Io> void narrowed(T t) {
        t.test();
//~^ J23001 override-equivalent-abstract-methods-narrow-throws
    }

    <T extends Io & Fnf> void deeper(T t) {
        t.test();
//~^ J23001 override-equivalent-abstract-methods-narrow-throws
    }

    void one(A a) {
        a.test();
//~^ J23001 override-equivalent-abstract-methods-narrow-throws
    }
}
