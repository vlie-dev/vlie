//! tests: J22014 qualified-enum-label-force-preview
//! options: -XDforcePreview
//! verdict: javac 25.0.5 reject h=9e58cdacf34ae09e compiler.err.enum.label.must.be.unqualified.enum@8:23
class QualifiedLabel {
    enum Color { RED, GREEN }
    int m(Color c) {
        switch (c) {
            case Color.RED: return 1;
//               ^^^^^^^^^ J22014 qualified-enum-label-force-preview
            default: return 0;
        }
    }
}
