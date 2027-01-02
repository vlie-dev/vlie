//! release: 17
//! tests: J27006 anonymous-class-selector
//! verdict: javac 27.0.1.1 reject h=5f9df566ae7a2666 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.pattern.switch,-)@7:16
class Selectors {
    void classify() {
        var value = new Object() {};
        switch (value) {
//             ^^^^^^^ J27006 anonymous-class-selector
            default: break;
        }
    }
}
