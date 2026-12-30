//! expect: none
//! tests: J01007 diamond-outside-creation
//! tests: J01007 missing-type
//! verdict: javac 27.0.1.1 accept h=e30c5b79c91367fc
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

class Diamonds {
    static class Outer<T> {
        class Inner<U> {}
    }

    List<String> field = new ArrayList<>();
    Map<String, List<String>> nested = new HashMap<>();
    Outer<String>.Inner<String> inner = new Outer<String>().new Inner<>();
    Outer<String> anonymous = new Outer<>() {};
}
