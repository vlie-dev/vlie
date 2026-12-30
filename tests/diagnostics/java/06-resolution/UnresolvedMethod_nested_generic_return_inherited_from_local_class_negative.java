//! tests: J06005 nested-generic-return-inherited-from-local-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8002d782f6ae4611
// A local class's inherited method whose return type nests the generic local
// superclass's type variable takes the substitution inside the nesting
// (JLS 4.5.2): `all()` of `B<T>` returning `List<T>` through
// `C extends B<String>` is a `List<String>`, and a generic method of `B`
// substitutes `T` beside its own type variable.
import java.util.ArrayList;
import java.util.List;
import java.util.Map;

class LocalNestedReturn {
    void m() {
        class B<T> {
            List<T> all() {
                return new ArrayList<>();
            }

            <K> Map<K, T> keyed(K key) {
                return null;
            }
        }
        class C extends B<String> {}
        int n = new C().all().get(0).length();
        n += new C().keyed(1).get(1).length();
    }
}
