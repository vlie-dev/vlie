//! tests: J08029 typed-variable
//! expect: none
//! verdict: javac 25.0.5 accept h=8a46e9300bc8baed
import java.util.List;

class BadForEachVariableValid {
    void f(List<String> names) {
        for (String s : names) {}
        for (var s : names) {}
    }
}
