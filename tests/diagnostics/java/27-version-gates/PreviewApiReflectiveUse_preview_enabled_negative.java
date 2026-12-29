//! preview: true
//! tests: J27024 reflective-preview-type-with-preview
//! expect: none
//! verdict: javac 27.0.1.1 accept h=06f8c341b48ebce0
import javax.lang.model.util.ElementScannerPreview;

class R {
    ElementScannerPreview<Void, Void> scanner;
}
