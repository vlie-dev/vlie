//! verdict: javac 27.0.1.1 reject h=3d8c7d5fcfb0f00d compiler.err.preview.feature.disabled.plural(compiler.misc.feature.primitive.patterns,-)@4:16
class PrimitiveSwitchSelectorPreviewOff {
    void f(boolean b) {
        switch (b) {
//~^ J27011 primitive-switch-selector-preview-off
            default -> {}
        }
    }
}
