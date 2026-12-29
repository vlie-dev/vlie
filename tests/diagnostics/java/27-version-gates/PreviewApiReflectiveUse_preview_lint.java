//! preview: true
//! xlint: preview
//! tests: J27024 reflective-preview-type-with-preview-lint
//! verdict: javac 27.0.1.1 accept h=3da220b95bafaa3f compiler.warn.is.preview.reflective@8:5
import javax.lang.model.util.ElementScannerPreview;

class R {
    ElementScannerPreview<Void, Void> scanner;
    //~^ J27024 reflective-preview-type-with-preview-lint
}
