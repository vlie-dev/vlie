//! tests: J22014 qualified-enum-label-force-preview
//! expect: none
//! preview: true
//! options: -XDforcePreview
//! verdict: javac 27.0.1.1 accept h=853144ae177fe81d
class QualifiedLabel {
    enum Color { RED, GREEN }
    int m(Color c) {
        switch (c) {
            case Color.RED: return 1;
            default: return 0;
        }
    }
}
