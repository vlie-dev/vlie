//! tests: J08001 anonymous-generic-method-type-parameter
//! verdict: javac 27.0.1.1 reject h=c6657b5f7f863193 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@13:39 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@24:46
import java.util.function.Supplier;

class Tester<A> {
    abstract static class Strategy {
        abstract <A> A pick(Supplier<A> supplier);
    }

    static final Strategy FIRST = new Strategy() {
        @Override
        <A> A pick(Supplier<A> supplier) {
            String text = supplier.get();
//                        ^ J08001 anonymous-generic-method-type-parameter
            A value = supplier.get();
            return value;
        }
    };

    enum Order {
        ONLY {
            @Override
            <A> A pick(Supplier<A> supplier) {
                Integer number = supplier.get();
//                               ^ J08001 anonymous-generic-method-type-parameter
                A value = supplier.get();
                return value;
            }
        };

        abstract <A> A pick(Supplier<A> supplier);
    }
}
