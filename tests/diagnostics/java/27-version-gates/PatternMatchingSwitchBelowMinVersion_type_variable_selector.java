//! release: 17
//! tests: J27006 type-variable-selector
//! verdict: javac 27.0.1.1 reject h=e9accce818df23cc compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.pattern.switch,-)@10:16
class Selectors {
    <T extends Integer> void exempt(T value) {
        switch (value) { default: break; }
    }

    <T extends String> void classify(T value) {
        switch (value) {
//             ^^^^^^^ J27006 type-variable-selector
            default: break;
        }
    }
}
