//! release: 15
//! tests: J27014 static-member-of-enum-and-switch-inner-class
//! verdict: javac 27.0.1.1 reject h=6b1e2987ee5fda85 compiler.err.icls.cant.have.static.decl@8:20 compiler.err.icls.cant.have.static.decl@16:32
enum Kind {
    ;

    class Inner {
        static int count;
//                 ^^^^^ J27014 static-member-of-enum-and-switch-inner-class
    }

    void run(int n) {
        switch (n) {
            case 1:
                class Local {
                    static int hits;
//                             ^^^^ J27014 static-member-of-enum-and-switch-inner-class
                }
                break;
        }
    }
}
