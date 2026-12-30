//! tests: J15039 non-overridable-varargs
//! expect: none
//! verdict: javac 27.0.1.1 accept h=93b0c68b35db6b9c
import java.util.List;
class Holder {
    @SafeVarargs
    static void shared(List<String>... values) {}
    @SafeVarargs
    final void sealed(List<String>... values) {}
    @SafeVarargs
    private void hidden(List<String>... values) {}
    @SafeVarargs
    Holder(List<String>... values) {}
}
interface Helpers {
    @SafeVarargs
    private void hidden(List<String>... values) {}
    @SafeVarargs
    static void shared(List<String>... values) {}
}
