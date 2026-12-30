//! verdict: javac 27.0.1.1 reject h=54ae1c6772e2c7a6 compiler.err.missing.meth.body.or.decl.abstract@5:18 compiler.err.missing.meth.body.or.decl.abstract@6:17 compiler.err.missing.meth.body.or.decl.abstract@7:18 compiler.err.missing.meth.body.or.decl.abstract@8:25 compiler.err.missing.meth.body.or.decl.abstract@12:14 compiler.err.missing.meth.body.or.decl.abstract@20:18 compiler.err.missing.meth.body.or.decl.abstract@24:17 compiler.err.missing.meth.body.or.decl.abstract@30:22 compiler.err.missing.meth.body.or.decl.abstract@33:10
// `default`, `static` and `private` make an interface method concrete, so it
// has a body whatever type the interface is in.
interface Actions {
    default void run(); //~ J02016 concrete-interface-method-without-body
    static void of(); //~ J02016 concrete-interface-method-without-body
    private void hidden(); //~ J02016 concrete-interface-method-without-body
    private static void shared(); //~ J02016 concrete-interface-method-without-body
    void act();

    class Nested {
        void inClass(); //~ J02016 nested-type-decides-the-body
        native void bound();
    }

    @interface Marker {
        int value();

        class Holder {
            void inHolder(); //~ J02016 nested-type-decides-the-body
        }
    }

    static void afterNested(); //~ J02016 concrete-interface-method-without-body
}

class Owner {
    interface Nested {
        void act();
        default void run(); //~ J02016 concrete-interface-method-without-body
    }

    void afterNested(); //~ J02016 concrete-method-without-body
}
