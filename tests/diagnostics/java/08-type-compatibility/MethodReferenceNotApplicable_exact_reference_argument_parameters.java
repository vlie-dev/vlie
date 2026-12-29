//! verdict: javac 27.0.1.1 reject h=340ca920262dac6c compiler.err.prob.found.req(compiler.misc.invalid.mref,-)@34:13 compiler.err.prob.found.req(compiler.misc.invalid.mref,-)@36:13 compiler.err.prob.found.req(compiler.misc.invalid.mref,-)@38:13 compiler.err.prob.found.req(compiler.misc.invalid.mref,-)@40:14
// An exact method reference is pertinent to applicability (JLS 15.12.2.2):
// a candidate whose function type passes an `Integer` where the referenced
// method takes a `String` is inapplicable, a static, a bound and an unbound
// reference alike, and javac's compact form reports it at the reference.
class ExactReferences {
    interface F {
        int apply(Integer i);
    }

    interface U {
        int apply(Integer s, Integer t);
    }

    static class MRef {
        static int len(String s) {
            return 0;
        }

        int self(String s) {
            return 0;
        }
    }

    static void one(F f) {}

    static void two(U u) {}

    static void over(F f) {}

    static void over(F f, int x) {}

    void run(MRef r) {
        one(MRef::len);
        //~^ J08010 exact-reference-argument-parameters
        one(r::self);
        //~^ J08010 exact-reference-argument-parameters
        two(MRef::self);
        //~^ J08010 exact-reference-argument-parameters
        over(MRef::len);
        //~^ J08010 exact-reference-argument-parameters
    }
}
