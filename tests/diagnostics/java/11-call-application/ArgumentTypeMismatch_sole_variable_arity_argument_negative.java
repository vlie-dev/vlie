//! tests: J11003 sole-variable-arity-argument
//! expect: none
//! verdict: javac 27.0.1.1 accept h=5eba1b0307671208
import java.util.Arrays;
import java.util.HashSet;
import java.util.List;
import java.util.Set;
import java.util.function.Supplier;

class T {
    void f(String[] arr) {
        List<List<String>> nested = Arrays.asList(Arrays.asList("a"));
        List<Supplier<String>> lambdas = Arrays.asList(() -> "x");
        List<Set<String>> diamond = Arrays.asList(new HashSet<>());
        List<String> fromArray = Arrays.asList(arr);
        List<String[]> wrapped = Arrays.asList(new String[][] {arr});
        List<Object> nul = Arrays.asList((Object) null);
    }
}
