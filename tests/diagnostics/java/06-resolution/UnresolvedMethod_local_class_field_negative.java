//! tests: J06005 method-found-through-local-class-field
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d9a093d0cb01bde4
// A named local class (`class WithSpy { ... }` declared inside a method
// body) has no `ItemTree` entry of its own — only its own declared methods
// were ever captured at lowering time. Its OTHER members, including
// ordinary fields, must still resolve exactly like a top-level class's own:
// mockito's own `class WithSpy { @Spy List<String> list; }` test idiom.
import java.util.List;

class T {
    void t1() {
        class WithSpy {
            List<String> list;
        }
        WithSpy withSpy = new WithSpy();
        int n = withSpy.list.size();
    }
}
