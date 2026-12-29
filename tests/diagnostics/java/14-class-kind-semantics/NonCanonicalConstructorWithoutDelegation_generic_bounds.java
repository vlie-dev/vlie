//! verdict: javac 27.0.1.1 reject h=e3239db8ab031fa3 compiler.err.non.canonical.constructor.invoke.another.constructor@7:5 compiler.err.var.might.not.have.been.initialized@9:5
record Bounded<T extends Number & Comparable<T>, U extends T>(U[] values) {
    Bounded(U[] values) {
        this.values = values;
    }

    Bounded(Integer[] values) {
//~^ J14026 non-canonical-constructor-without-this-call
    } //~ J21001
}
