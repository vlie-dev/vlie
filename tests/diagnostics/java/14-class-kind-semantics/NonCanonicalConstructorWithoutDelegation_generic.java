//! verdict: javac 27.0.1.1 reject h=649338990f9e7f5c compiler.err.non.canonical.constructor.invoke.another.constructor@7:5 compiler.err.var.might.not.have.been.initialized@9:5
record Box<T>(T value) {
    Box(T value) {
        this.value = value;
    }

    Box(int value) {
//~^ J14026 non-canonical-constructor-without-this-call
    } //~ J21001
}
