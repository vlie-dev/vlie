//! tests: J06007 local-record-component
//! expect: none
//! verdict: javac 27.0.1.1 accept h=126c0a218e967cba
// near miss: a local record's component names an imported type and the
// record's own member type, which are in scope in its header.
import java.util.List;

class Holder {
    void method() {
        record Local(List<String> names, Inner inner) {
            class Inner {}
        }
    }
}
