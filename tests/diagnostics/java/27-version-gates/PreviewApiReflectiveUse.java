//! tests: J27024 reflective-preview-type-without-preview
//! verdict: javac 27.0.1.1 accept h=82ad214b41651cfc compiler.warn.is.preview.reflective@6:5 compiler.warn.is.preview.reflective@10:41
import javax.lang.model.util.ElementScannerPreview;

class R {
    ElementScannerPreview<Void, Void> scanner;
    //~^ J27024 reflective-preview-type-without-preview

    Object make() {
        return new javax.lang.model.util.SimpleTypeVisitorPreview<Void, Void>() {};
        //~^ J27024 reflective-preview-type-without-preview
    }
}
