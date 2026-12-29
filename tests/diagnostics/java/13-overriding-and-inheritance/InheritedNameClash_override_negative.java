//! tests: J13023 same-signature-or-erased-signature
//! expect: none
//! verdict: javac 27.0.1.1 accept h=29197ea9ac2cd538
import java.util.List;

class Box<X> {
    static class Base {
        void put(Box<String> box) { }
        void add(List<String> items) { }
    }

    static class Child extends Base {
        void put(Box<String> box) { }
        @SuppressWarnings("rawtypes")
        void add(List items) { }
    }
}
