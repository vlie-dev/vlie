//! tests: J08034 local-class-constructor-ref
//! expect: none
//! verdict: javac 27.0.1.1 accept h=431fb94fa9493ed2
import java.util.List;
import java.util.stream.Collectors;
class LocalCtorRef {
    void f(List<String> items) {
        class Wrapper {
            final String s;
            Wrapper(String s) { this.s = s; }
        }
        List<Wrapper> wrapped = items.stream().map(Wrapper::new).collect(Collectors.toList());
        if (wrapped.isEmpty()) {}
    }
}
