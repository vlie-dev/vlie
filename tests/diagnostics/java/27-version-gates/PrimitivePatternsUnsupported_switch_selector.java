//! release: 21
//! verdict: javac 27.0.1.1 reject h=63304b2125daf52c compiler.err.preview.feature.disabled.plural(compiler.misc.feature.primitive.patterns,-)@5:16
class PrimitiveSwitchSelectorBelowLatest {
    void f(long l) {
        switch (l) {
//~^ J27013 primitive-switch-selector-below-latest
            default -> {}
        }
    }
}
