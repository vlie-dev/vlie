//! verdict: javac 27.0.1.1 reject h=9be9ff27fd139d88 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@22:25 compiler.err.cant.resolve.location.args(compiler.misc.location.1,kindname.method)@28:17
class Probe {
    interface Builder<B extends Builder<B>> extends Cloneable {
        B clone();
        B model(String name);
    }

    interface BareBuilder<B extends BareBuilder<B>> extends Cloneable {
        B model(String name);
    }

    static Builder<?> builder() {
        return null;
    }

    static BareBuilder<?> bareBuilder() {
        return null;
    }

    void check() {
        var defaults = builder().model("initial");
        defaults.clone().missing();
//      ^^^^^^^^^^^^^^^^^^^^^^^^^^ J06005 method-missing-on-source-type
    }

    void checkBare() {
        var defaults = bareBuilder().model("initial");
        defaults.clone();
//      ^^^^^^^^^^^^^^^^ J06005 method-missing-on-source-type
    }
}
