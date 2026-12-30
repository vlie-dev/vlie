//! tests: J08043 value-with-its-own-error
//! verdict: javac 27.0.1.1 reject h=bce67cad08b13803 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@8:20 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@8:28 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@16:24 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@16:25
// javac reports the value at its tree's own position, so an error at another
// position inside the value stays.
class Main {
    void operator() {
        Runnable task = () -> {
            return missing + 1;
//~^ J08043
//~^^ J06004
        };
    }

    void argument() {
        Runnable task = () -> {
            return call(missing);
//~^ J08043
//~^^ J06004
        };
    }

    int call(int value) {
        return value;
    }
}
