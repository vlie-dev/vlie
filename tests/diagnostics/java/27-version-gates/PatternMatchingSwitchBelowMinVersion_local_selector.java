//! release: 17
//! tests: J27006 local-class-selector
//! verdict: javac 27.0.1.1 reject h=c0daa1c1ea80781b compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.pattern.switch,-)@8:16
class Selectors {
    static void classify() {
        class Local {}
        Local value = null;
        switch (value) {
//             ^^^^^^^ J27006 local-class-selector
            default: break;
        }
    }
}
