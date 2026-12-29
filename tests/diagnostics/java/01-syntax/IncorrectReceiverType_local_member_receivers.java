//! tests: J01097 local-member-receivers
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f9bf9368d4be5294
import java.util.Map.Entry;
class Nested {
    class M {}
    void m() {
        class L {
            class M { void f(M this) {} void g(L.M this) {} }
            class Entry { void f(Entry this) {} }
            class String { void f(String this) {} }
            void own(L this) {}
        }
        Object o = new Object() {
            class M { class String { void f(String this) {} } }
        };
    }
}
