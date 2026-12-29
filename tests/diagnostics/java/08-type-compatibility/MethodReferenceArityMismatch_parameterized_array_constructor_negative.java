//! tests: J08034 reference-fits-a-candidate
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9d9f8d22b89fe584
// An array constructor reference to the array of a parameterized class,
// `Class<?>[]::new`, takes one `int` (JLS 15.13.1), never a constructor of
// the class itself, and creates the array type it names.
import java.lang.reflect.Method;
import java.util.Arrays;
import java.util.Map;
import java.util.Set;

class ParameterizedArrayConstructors {
    Class<?>[] parameters(Method method, Set<Map.Entry<String, Integer>> set) {
        Map.Entry<?, ?>[] entries = set.toArray(Map.Entry<?, ?>[]::new);
        Object[] more = set.stream().toArray(Map.Entry<?, ?>[]::new);
        Class<?>[][] nested = Arrays.stream(method.getParameterTypes())
            .map(c -> new Class<?>[] {c})
            .toArray(Class<?>[][]::new);
        String[] names = set.stream().map(Map.Entry::getKey).toArray(String[]::new);
        return Arrays.stream(method.getParameterTypes()).limit(1).toArray(Class<?>[]::new);
    }
}
