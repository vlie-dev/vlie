//! tests: J08022 intersection-of-two-names
//! tests: J08022 intersection-of-two-signatures
//! verdict: javac 27.0.1.1 reject h=c9fb86bcd8e362ed compiler.err.prob.found.req(compiler.misc.not.a.functional.intf.1,-)@21:23 compiler.err.prob.found.req(compiler.misc.not.a.functional.intf.1,-)@23:23
// The abstract methods of two components are two methods of the intersection
// when their names differ, `run()` beside `test()`, or their parameters do,
// `test(String)` beside `test()` (JLS 9.9, REQ-6886).
class Targets {
    interface D {
        void test();
    }

    interface R {
        void run();
    }

    interface S {
        void test(String s);
    }

    void use() {
        D a = (R & D) () -> {};
//~^ J08022 intersection-of-two-names
        D b = (S & D) () -> {};
//~^ J08022 intersection-of-two-signatures
    }
}
