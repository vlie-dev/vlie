//! release: 17
//! tests: J27006 captured-and-typevar-labels
//! verdict: javac 27.0.1.1 reject h=7a2b9333a8eec5d2 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@35:18 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@38:18 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@41:18 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@44:24 compiler.err.const.expr.req@57:18 compiler.err.const.expr.req@60:18 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@70:18 compiler.err.const.expr.req@73:18 compiler.err.const.expr.req@76:18 compiler.err.const.expr.req@79:30 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@82:24 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.pattern.switch,-)@91:16
class CapturedAndTypeVarLabels {
    interface Holder<T> {
        T get();
    }

    interface Self<S extends Self<S>> {
        S self();
    }

    interface Foo<A extends Foo<A, B>, B extends Bar<A, B>> {
        A a();
    }

    interface Bar<A extends Foo<A, B>, B extends Bar<A, B>> {
        B b();
    }

    enum Color {
        RED
    }

    int k() {
        return 1;
    }

    <T extends Integer> T getT() {
        return null;
    }

    void capturedIntegerDirect(Holder<? extends Integer> h, int k) {
        switch (h.get()) {
            case 1:
//               ^ J08001
                break;
            case "bad":
//               ^^^^^ J08001
                break;
            case k:
//               ^ J08001
                break;
            case this.k():
//               ^^^^^^^^ J08001
                break;
            default:
                break;
        }
    }

    void capturedIntegerProjected(Holder<? extends Integer> h, int k) {
        var v = h.get();
        switch (v) {
            case 1:
                break;
            case v:
//               ^ J22017
                break;
            case k:
//               ^ J22017
                break;
            default:
                break;
        }
    }

    <U extends Integer, T extends U> void transitiveTypeVar(T x, T y) {
        switch (x) {
            case 1:
//               ^ J08001
                break;
            case y:
//               ^ J22017
                break;
            case (y):
//                ^ J22017
                break;
            case this.<T>getT():
//               ^^^^^^^^^^^^^^ J22017
                break;
            case this.k():
//               ^^^^^^^^ J08001
                break;
            default:
                break;
        }
    }

    void capturedArrayNeedsPatternSwitch(Holder<? extends String[]> h) {
        switch (h.get()) {
//             ^^^^^^^^^ J27006 captured-and-typevar-labels
            default:
                break;
        }
    }

    void capturedStringNeedsPatternSwitch(Holder<? extends String> h) {
        switch (h.get()) {
            default:
                break;
        }
    }

    void recursiveAndSiblingCapturesNeedPatternSwitch(Self<?> s, Foo<?, ?> f) {
        switch (s.self()) {
            default:
                break;
        }
        switch (f.a()) {
            default:
                break;
        }
    }

    void capturedEnumNeedsPatternSwitch(Holder<? extends Color> h) {
        switch (h.get()) {
            default:
                break;
        }
    }
}
