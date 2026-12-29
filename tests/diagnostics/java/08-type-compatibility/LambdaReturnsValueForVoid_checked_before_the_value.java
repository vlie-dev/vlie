//! tests: J08043 checked-before-the-value
//! verdict: javac 27.0.1.1 reject h=ebc656c2ee111972 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@8:20 compiler.err.dot.class.expected@8:23 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@16:20 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@23:20 compiler.err.unexpected.type@29:31 compiler.err.dot.class.expected@29:34
// javac checks that a lambda with a `void` target returns no value before it
// attributes the value. An expression body is attributed first.
class Main {
    void type() {
        Runnable task = () -> {
            return int;
//~^ J08043
//~^^ J01089
        };
    }

    void name() {
        Runnable task = () -> {
            return missing;
//~^ J08043
        };
    }

    void lambda() {
        Runnable task = () -> {
            return () -> 1;
//~^ J08043
        };
    }

    void expressionBody() {
        Runnable task = () -> int;
//~^ J08006
//~^^ J01089
    }
}
