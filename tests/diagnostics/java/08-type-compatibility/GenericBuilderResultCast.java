//! verdict: javac 27.0.1.1 reject h=070993936e4ab09b compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@26:55 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@30:28
// Casting the result of an F-bounded generic builder method to a concrete
// generated builder subclass is allowed, while casting to an unrelated final
// class remains inconvertible.
public class GenericBuilderResultCast {
    static abstract class Lite<M extends Lite<M, B>, B extends Lite.Builder<M, B>> {
        static class Builder<M extends Lite<M, B>, B extends Builder<M, B>> {}

        <T extends Lite<T, U>, U extends Builder<T, U>> U createBuilder() {
            return null;
        }
    }

    static final class Prefs extends Lite<Prefs, Prefs.PrefsBuilder> {
        static final class PrefsBuilder extends Lite.Builder<Prefs, PrefsBuilder> {}
        static final Prefs DEFAULT = new Prefs();

        static PrefsBuilder newBuilder() {
            return (PrefsBuilder) DEFAULT.createBuilder();
        }
    }

    static final class Unrelated {}

    static Unrelated invalidGenericResultCast() {
        return (Unrelated) Prefs.DEFAULT.createBuilder(); //~ J08007
    }

    static Unrelated invalidCast(Prefs prefs) {
        return (Unrelated) prefs; //~ J08007
    }
}
