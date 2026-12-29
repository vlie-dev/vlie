//! tests: J06007 known-supertype-of-body-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=28a068d5aa6bb179
// The supertype clause of a local class sees its own name and type
// parameters, the local classes declared before it, the enclosing method's
// and class's type parameters, the enclosing class's member types and the
// imports; an anonymous class's creation sees the same at the creation.
import java.util.AbstractList;
import java.util.Map;

class Holder<C> {
    static class Base {}

    interface Marker {}

    <M> void method() {
        class Earlier {}
        class Own implements Comparable<Own> {
            public int compareTo(Own o) {
                return 0;
            }
        }
        class Sub<S> extends Base implements Marker, Comparable<S> {
            public int compareTo(S o) {
                return 0;
            }
        }
        class Later extends Earlier {}
        abstract class Generic extends AbstractList<M> implements Map.Entry<C, M> {}
        class Outer {
            class Member extends Earlier {}

            class Sibling extends Member {}
        }
        Object anonymous = new Earlier() {};
        Object other = new Base() {};
        Runnable task = new Runnable() {
            public void run() {
                class Inside extends Earlier implements Marker {}
            }
        };
    }
}
