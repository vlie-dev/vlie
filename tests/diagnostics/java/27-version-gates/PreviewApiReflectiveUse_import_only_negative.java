//! tests: J27024 reflective-preview-type-imported-only
//! expect: none
//! verdict: javac 25.0.5 accept h=f963911495aa85e0
import javax.lang.model.util.ElementScannerPreview;

/** Scans like {@link ElementScannerPreview} does. */
class R {
    Object scanner;
}
