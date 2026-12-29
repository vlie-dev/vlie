//! tests: J06005 var-of-a-recursive-capture
//! verdict: javac 27.0.1.1 reject h=7b9f5693c417653c compiler.err.cant.resolve.location.args(compiler.misc.location.1,kindname.method)@29:16 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@30:23
// A `var` initialized with a capture of `Builder<?>` declares the capture's
// upward projection, `Builder<?>`: the capture's own bound names it, and that
// cycle projects to `?` (JLS 4.10.5). So the variable has `Builder`'s members
// and no others.
abstract class Builder<T extends Builder<T>> {
    abstract T self();

    abstract <V> T with(V value);

    abstract String done();
}

class Use {
    static native Builder<?> builder();

    void members() {
        var builder = builder().self();
        builder.self().done();
        builder.with(1).done();
        Builder<?> declared = builder;
        var again = builder.self();
        again.with("a").self().done();
    }

    void missing() {
        var builder = builder().self();
        builder.missing(); //~ J06005
        builder.self().missing(); //~ J06005
    }
}
