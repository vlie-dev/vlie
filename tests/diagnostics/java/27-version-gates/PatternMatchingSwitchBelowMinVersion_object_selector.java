//! release: 17
//! tests: J27006 object-selector-below-release-21
//! verdict: javac 27.0.1.1 reject h=f2d0dd0c94c8d914 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.pattern.switch,-)@6:16
class Selectors {
    int classify(Object value) {
        switch (value) {
//             ^^^^^^^ J27006 object-selector-below-release-21
            default:
                return 0;
        }
    }

    int text(CharSequence value) {
        return switch (value) {
            default -> 1;
        };
    }
}
