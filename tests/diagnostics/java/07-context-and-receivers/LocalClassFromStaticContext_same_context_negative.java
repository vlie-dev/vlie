//! tests: J07014 local-class-created-in-its-own-context
//! expect: none
//! verdict: javac 27.0.1.1 accept h=45f6b1e643ea210f
class Factory {
    static Object build() {
        class Part { }
        record Holder() {
            static Object make() {
                class Inner { }
                return new Inner();
            }
        }
        return new Part();
    }

    Object run() {
        class Part {
            Object copy() { return new Part(); }
        }
        return new Part();
    }
}
