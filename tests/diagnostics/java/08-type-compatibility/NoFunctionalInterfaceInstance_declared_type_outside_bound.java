//! tests: J08028 declared-type-outside-bound
//! verdict: javac 27.0.1.1 reject h=578384187499413d compiler.err.prob.found.req(compiler.misc.no.suitable.functional.intf.inst,-)@8:20
class Targets {
    interface Sink<X extends Number> {
        void take(X x);
    }

    Sink<?> sink = (String s) -> { };
//~^ J08028 declared-type-outside-bound
}
