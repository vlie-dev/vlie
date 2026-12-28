//! release: 27
//! verdict: javac 27.0.1.1 reject h=058991bd438beaee compiler.err.preview.feature.disabled.plural(compiler.misc.feature.primitive.patterns,-)@5:16
class T {
    void f(boolean b) {
        switch (b) {
//~^ J27011 primitive-switch-selector-preview-release-27
            default -> {}
        }
    }
}
