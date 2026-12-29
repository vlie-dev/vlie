//! tests: J11003 diamond-solves-a-class-parameter-through-another-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ff2acc3a62283760
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collection;
import java.util.List;

class Nested<T, C extends Collection<T>> {
    C values;

    Nested(C values) { this.values = values; }

    static void use() {
        List<Nested<String, List<String>>> wrapped = Arrays.asList(new Nested<>(Arrays.asList("foo")));
        Nested<String, List<String>> direct = new Nested<>(Arrays.asList("foo"));
        Object plain = new Nested<>(new ArrayList<String>());
    }
}
