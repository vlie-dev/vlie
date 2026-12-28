//! release: 26
//! verdict: javac 26.0.2.1 reject h=edb113a4035f7046 compiler.err.preview.feature.disabled.plural(compiler.misc.feature.primitive.patterns,-)@5:16
class T {
    void f(boolean b) {
        switch (b) {
//~^ J27011 primitive-switch-selector-preview-release-26
            default -> {}
        }
    }
}
