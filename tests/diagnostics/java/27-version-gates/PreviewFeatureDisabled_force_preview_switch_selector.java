//! tests: J27011 force-preview-switch-selector
//! options: -XDforcePreview
//! verdict: javac 27.0.1.1 reject h=964cea2f17d9675a compiler.err.preview.feature.disabled.plural(compiler.misc.feature.pattern.switch,-)@6:16
class SwitchOnObject {
    void m(Object o, Object p) {
        switch (o) {
//             ^^^ J27011 force-preview-switch-selector
            default:
        }
        switch (p) {
            default:
        }
    }
}
