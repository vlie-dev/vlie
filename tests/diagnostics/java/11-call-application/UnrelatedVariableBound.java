//! verdict: javac 27.0.1.1 reject h=f64d9a580bf994f5 compiler.err.cant.apply.symbol.noargs(compiler.misc.explicit.param.do.not.conform.to.bounds,kindname.method)@6:31
class UnrelatedVariableBound {
    static <T extends Comparable<?>> void accept(T item) {}

    <C extends Runnable, D extends C> void use(D item) {
        UnrelatedVariableBound.<D>accept(item); //~ J11011 raw-wildcard-witness
    }
}
