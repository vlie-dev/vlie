//! tests: J27022 force-preview-switch-selector
//! preview: true
//! xlint: preview
//! options: -XDforcePreview
//! verdict: javac 27.0.1.1 accept h=568b9431eb0e8dad compiler.warn.preview.feature.use.plural(compiler.misc.feature.pattern.switch,-)@8:16 compiler.warn.preview.feature.use.plural(compiler.misc.feature.pattern.switch,-)@12:16
class SwitchOnObject {
    void m(Object o, Object p) {
        switch (o) {
//             ^^^ J27022 force-preview-switch-selector
            default:
        }
        switch (p) {
//             ^^^ J27022 force-preview-switch-selector
            default:
        }
    }
}
