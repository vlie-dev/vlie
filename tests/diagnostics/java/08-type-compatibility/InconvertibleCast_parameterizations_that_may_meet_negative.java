//! tests: J08007 parameterizations-that-may-meet
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8b3d8babf89ea4c3
import java.util.ArrayList;
import java.util.Collection;
import java.util.List;

class Casts<T> {
    @SuppressWarnings("unchecked")
    void run(List<?> any, Collection<String> strings, List<? extends Number> numbers, List<T> ts) {
        Object a = (List<String>) any;
        Object b = (ArrayList<String>) strings;
        Object c = (List<Integer>) numbers;
        Object d = (List<String>) (Object) ts;
        Object e = (List<T>) any;
    }
}
