//! tests: J27022 force-preview-instanceof
//! tests: J27011 force-preview-instanceof
//! expect: none
//! preview: true
//! options: -XDforcePreview
//! verdict: javac 27.0.1.1 accept h=72a5a7d328e1f6da
import java.util.Collection;
import java.util.List;
class InstanceofGates {
    boolean m(String s, Collection<String> c) {
        return s instanceof CharSequence cs && c instanceof List<String> l;
    }
}
