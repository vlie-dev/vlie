//! tests: J28019 declaration-without-comment
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 accept h=a74298560b3f19bb compiler.warn.dc.missing.comment@4:1 compiler.warn.dc.missing.comment@6:9 compiler.warn.dc.missing.comment@8:10 compiler.warn.dc.missing.comment@13:9 compiler.warn.dc.missing.comment@21:14
interface Checks {
//~^ J28019 declaration-without-comment
    int A = 1;
    //~^ J28019 declaration-without-comment
    void run();
    //~^ J28019 declaration-without-comment

    /** Shapes. */
    enum Shape {
        CIRCLE,
        //~^ J28019 declaration-without-comment
        /** A square. */
        SQUARE
    }

    /** Doc. */
    interface Inner {
        void walk();
        //~^ J28019 declaration-without-comment
    }
}
