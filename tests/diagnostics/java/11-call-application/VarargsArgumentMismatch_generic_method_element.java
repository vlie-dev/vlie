//! verdict: javac 27.0.1.1 reject h=f5835f779bc13a79 compiler.err.cant.apply.symbol(compiler.misc.infer.varargs.argument.mismatch,kindname.method)@7:13
class Joiner {
    <X> void join(X first, String... rest) {
    }

    void run() {
        this.join("", 1);
        //~^ J11004 generic-method-element
    }
}
