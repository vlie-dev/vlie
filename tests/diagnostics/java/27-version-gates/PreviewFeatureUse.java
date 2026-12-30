//! preview: true
//! xlint: preview
//! verdict: javac 27.0.1.1 accept h=900e204783e66add compiler.warn.preview.feature.use.plural(compiler.misc.feature.primitive.patterns,-)@6:23 compiler.warn.preview.feature.use.plural(compiler.misc.feature.primitive.patterns,-)@8:18
class Flags {
    int pick(boolean sel) {
        return switch (sel) {
//~^ J27022 boolean-selector
            case true -> 1;
//~^ J27022 boolean-constant-label
            default -> 2;
        };
    }
}
