//! tests: J05016 field-dropped-or-distinct
//! expect: none
//! verdict: javac 27.0.1.1 accept h=2973d75a89623e15
class Outer {
    int field;
    void method() {}
    static class Holder {
        Outer this$0 = null;
    }
    static class Other {
        String this$0 = null;
    }
    class Unused extends Holder {
        int own() { return 1; }
    }
    class ReadsInConstructor extends Holder {
        ReadsInConstructor() { method(); }
    }
    class OtherType extends Other {
        int read() { return field; }
    }
    static class Nested extends Holder {
        int own() { return 1; }
    }
    class Deeper {
        class Innermost extends Holder {
            int read() { return field; }
        }
    }
}
