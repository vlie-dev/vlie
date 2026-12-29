//! tests: J27022 no-force-preview
//! tests: J27011 no-force-preview
//! expect: none
//! preview: true
//! xlint: preview
//! verdict: javac 27.0.1.1 accept h=a3c26c23c15dc346
import java.util.function.Function;
class PreviewFeatureUse {
    void test(String t) {
        Function<String, String> f = (var s) -> s;
        record R() {}
        switch (t) {
            case null:
            default:
        }
    }
}
