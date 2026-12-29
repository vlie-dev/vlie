//! tests: J06007 local-class-from-inner-class-method
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d5ae8dee4c63a7ae
import java.util.function.Supplier;

class Factory {
    Supplier<Object> anonymous() {
        class Local {}
        return new Supplier<Object>() {
            @Override
            public Object get() {
                return new Local();
            }
        };
    }

    Object sibling() {
        class Part {}
        class Whole {
            Object make() {
                return new Part();
            }
        }
        return new Whole().make();
    }
}
