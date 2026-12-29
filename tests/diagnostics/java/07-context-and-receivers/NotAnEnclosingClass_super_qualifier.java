//! verdict: javac 27.0.1.1 reject h=fb8a476f06d8c201 compiler.err.not.encl.class@5:10 compiler.err.not.encl.class@16:10 compiler.err.not.encl.class@18:14 compiler.err.not.encl.class@26:22
interface I {
    default void run() {}
    static void test() {
        I.super.run();
//      ^^^^^^^ J07003 invalid-interface-super
    }
}

class Other {}

class Use implements I {
    void valid() { I.super.run(); }

    static void test() {
        I.super.run();
//      ^^^^^^^ J07003 invalid-interface-super
        Other.super.toString();
//      ^^^^^^^^^^^ J07003 unrelated-super
    }

    void enclosing() {
        interface Local {
            default void run() {}
            static void test() {
                Local.super.run();
//              ^^^^^^^^^^^ J07003 invalid-interface-super
            }
        }
    }
}
